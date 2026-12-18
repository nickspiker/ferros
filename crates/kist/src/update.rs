//! The A/B updater's checks (docs/FLASHER.md "Updating while locked" (a); the owner, 2026-12-06: "Updates with the locked bootloader, we got that handled? OTA would be nice"): what the kernel checks before it writes the boot slot not running, one code for the kernel, the installer and the bridge.
//!
//! - **The release** (tools/flash release.rs, the published shape): one VSF document signed with the ferros key's three eggs ([`signed_by`]), its signer `ke` in the header; section `release` (`channel`, `commit` the git SHA-1 as `hs`); one `artefact` section a file (`role`, `name`, `board`, `size`, `hash` the BLAKE3 as `hb`). The boot image is the artefact of role 2 for the board, exactly one.
//! - **The image**: the whole boot partition as published, the AVB footer in its last 64 bytes (libavb `AvbFooter`: magic "AVBf", the vbmeta's offset at byte 20 and its size at 28, big-endian), the vbmeta there (libavb `AvbVBMetaImageHeader`: magic "AVB0", the rollback index at byte 112, big-endian u64, the rollback index location at byte 124, big-endian u32). Its length is the release's size and the partition's, its BLAKE3 the release's.
//! - **The rollback index**: never below what the bootloader stored. That store is not readable from ferros (most likely the secure element's AVB app on these Titan M2 Pixels, reached only thru GSA's mailbox, which ferros does not speak; not proven), so the check is against a bound proven from what is readable: the running boot image's own index. A locked bootloader boots an image only when its index is at least the stored one, so the running image's index is at least the stored one, and an image at or above the running one is at or above the stored one. An unlocked bootloader enforces no index, and the same check holds the update to no downgrade. The running image's index unreadable is a refusal, never a guess.
//! - **The programs** (docs/FLASHER.md "The programs ride with the kernel", 2026-12-07): the release's capsules for the board (role 3, `name` the process's vault name, `size`, `hash` the BLAKE3), every one of them handed over with the image and bound to its kernel (`system`). The boot artefact must name `built`, the commit its kernel stamps, which the set is bound to; a release with no capsule for the board is refused, so an update of the kernel alone is no longer taken.
//! - **Board values** (docs/FLASHER.md "Board values", 2026-12-09): one `value` section each in the same signed document (`board`, `name` the full vault name, `size`, `hash` the BLAKE3 as `hb`), so the ferros key's signature covers them as it covers the programs. A section, not an artefact's role: a reader from before them (a kernel, an installer) passes over a section it does not know, where an unknown role stops the installer's read of the whole release. Only a name under `system::VALUE_SCOPES`; each name once. They are handed over as the programs are, kept as objects, and named by the slot's set (`system`), whose id covers them, so the approve does too. A release with none is a release as before.
//! - **The approve** names the image and its programs: its request number is the first seven bytes of `approve_id` (ahau_core::approve `UPDATE`), the image's BLAKE3 and the set's id together, so an approve given for one update never writes another.

use alloc::string::String;
use alloc::vec::Vec;

/// The release's role number for the whole boot partition (tools/flash release.rs `Role::Boot`).
pub const ROLE_BOOT: u64 = 2;
/// The release's role number for a system capsule (tools/flash release.rs `Role::Capsule`).
pub const ROLE_CAPSULE: u64 = 3;

/// One of ferros's programs as a release names it: the process's vault name, the capsule's length and its BLAKE3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capsule {
    pub name: String,
    pub size: u64,
    pub blake3: [u8; 32],
}

/// What a release offers this board: the commit it was built from, its boot image and its programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The ferros commit (git SHA-1, 20 bytes): the release's own, the tools'.
    pub commit: [u8; 20],
    /// The commit the boot image's kernel was built at (the artefact's `built`): what that kernel stamps and what its programs are bound to.
    pub built: [u8; 20],
    /// The channel was `production`.
    pub production: bool,
    /// The boot image's length in bytes and its BLAKE3.
    pub size: u64,
    pub blake3: [u8; 32],
    /// The board's programs, in the release's order.
    pub capsules: Vec<Capsule>,
    /// The board's values (module docs), in the release's order: each a full vault name under `system::VALUE_SCOPES`, its length and its BLAKE3. Empty for a release with none.
    pub values: Vec<Capsule>,
}

impl Offer {
    /// The set's id (`system::set_id_with`) of the programs and board values it carries.
    pub fn set_id(&self) -> [u8; 32] {
        crate::system::set_id_with(&self.capsules, &self.values)
    }

    /// Everything handed over beside the image, each object once: the programs, then the board values whose bytes no earlier one has (two names of the same bytes are one object, sent and kept once). True for a board value.
    pub fn carried(&self) -> Vec<(&Capsule, bool)> {
        let mut out: Vec<(&Capsule, bool)> = self.capsules.iter().map(|c| (c, false)).collect();
        for v in &self.values {
            if !out.iter().any(|(o, _)| o.blake3 == v.blake3) {
                out.push((v, true));
            }
        }
        out
    }

    /// The program or board value whose object is at `blake3`: what a sender looks up when the device asks for one.
    pub fn object(&self, blake3: &[u8; 32]) -> Option<&Capsule> {
        self.capsules.iter().chain(&self.values).find(|c| &c.blake3 == blake3)
    }

    /// What the approve names (`approve_id`).
    pub fn approve_id(&self) -> [u8; 32] {
        approve_id(&self.blake3, &self.set_id())
    }
}

/// The approve's subject: the image's BLAKE3 and its programs' set id hashed together, so one number names both (ahau_core::approve `image_arg` takes its first seven bytes).
pub fn approve_id(image: &[u8; 32], set: &[u8; 32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("ferros 2026-12-07 update approve");
    h.update(image);
    h.update(set);
    *h.finalize().as_bytes()
}

/// Every scheme a release carries an egg of, and a reader holds it to (owner, 2026-12-17: "keep the single blake but make sure the sig is not one egg"; "same three eggs but the Spirix version"): Ed25519, FN-DSA-512 signed in Spirix arithmetic (vsf's scheme 3, `gn`), and SLH-DSA.
/// One curve, one lattice and one hash: a release is forged only by breaking all three.
#[cfg(feature = "native")]
pub const RELEASE_MASK: fgtw::fleet::scheme::Mask = fgtw::fleet::scheme::MASK_SPIRIX;

/// The release checked against the ferros key's bundle (`native::ferros_bundle`) and read for `board`'s boot image (`husky`, `akita`). A production build takes only the production channel.
#[cfg(feature = "native")]
pub fn release(doc: &[u8], board: &str, production: bool) -> Result<Offer, &'static str> {
    let bundle = crate::native::ferros_bundle().ok_or("this build pins no bundle for the ferros key (native::FERROS_BUNDLE is not set yet), so it takes no release")?;
    release_for(doc, board, production, &bundle)
}

/// The rule for a release's signature, the one every reader applies (the kernel, the installer, the bridge): the header's key is `bundle`'s Ed25519 key, and an egg of every scheme in [`RELEASE_MASK`] verifies against `bundle` over the file's hash.
/// A release signed once (one `ge`, the form before 2026-12-18) carries no egg list and is refused here, never read (owner, 2026-09-24, of old forms: a reader left alive is a hatch).
#[cfg(feature = "native")]
pub fn signed_by(doc: &[u8], bundle: &fgtw::pq::KeyBundle) -> Result<(), &'static str> {
    use vsf::types::VsfType;
    let (h, _) = vsf::file_format::VsfHeader::decode_strict(doc).map_err(|_| "the release's header does not decode")?;
    if !matches!(h.signature, Some(VsfType::gm(_))) {
        return Err("the release carries no egg list: one signed once (the form before 2026-12-18), or not signed, is not read");
    }
    // vsf checks the Ed25519 egg against the header's key over the file's hash (the whole slot zeroed) and hands back every egg and that hash.
    let (signer, eggs, hash) = vsf::verification::header_eggs(doc).map_err(|_| "the release's Ed25519 egg does not verify over its bytes")?;
    if signer != bundle.ed25519() {
        return Err("the release is signed by another key than the ferros key");
    }
    if !fgtw::pq::verify_eggs(&eggs, bundle, &hash, RELEASE_MASK) {
        return Err("the release's eggs do not all verify: it must carry an Ed25519, an FN-DSA-512 (Spirix) and an SLH-DSA signature, every one the ferros key's, and no other");
    }
    Ok(())
}

/// `release` with `bundle` as the one trusted (the tests stand a key of their own in for the ferros key, whose seed they never hold).
#[cfg(feature = "native")]
pub fn release_for(doc: &[u8], board: &str, production: bool, bundle: &fgtw::pq::KeyBundle) -> Result<Offer, &'static str> {
    use vsf::file_format::VsfHeader;
    signed_by(doc, bundle)?;
    let (h, end) = VsfHeader::decode_strict(doc).map_err(|_| "the release's header does not decode")?;
    let sections = h.sections(doc, end).map_err(|_| "the release's sections do not decode")?;
    let r = sections.iter().find(|s| s.name == "release").ok_or("the release has no `release` section")?;
    let commit: [u8; 20] = r.bytes("commit").and_then(|b| b.try_into().ok()).ok_or("the release has no 20-byte `commit`")?;
    let is_production = r.text("channel") == Some("production");
    if production && !is_production {
        return Err("a release not of the production channel: a production build takes only those");
    }
    let mut boot = sections.iter().filter(|s| s.name == "artefact" && s.uint("role") == Some(ROLE_BOOT) && s.text("board") == Some(board));
    let a = boot.next().ok_or("the release has no boot image for this board")?;
    if boot.next().is_some() {
        return Err("the release names two boot images for this board");
    }
    let size = a.uint("size").ok_or("the boot image's artefact has no `size`")?;
    let blake3 = a.bytes32("hash").ok_or("the boot image's artefact has no 32-byte `hash`")?;
    let built: [u8; 20] = a.bytes("built").and_then(|b| b.try_into().ok()).ok_or("the boot image names no 20-byte `built` commit, so its programs cannot be bound to its kernel (a release published before 2026-12-06)")?;
    let mut capsules: Vec<Capsule> = Vec::new();
    for s in sections.iter().filter(|s| s.name == "artefact" && s.uint("role") == Some(ROLE_CAPSULE) && s.text("board").is_none_or(|b| b == board)) {
        let name = s.text("name").ok_or("a program's artefact has no `name`")?;
        if !crate::system::name_ok(name) {
            return Err("a program's name is not a vault name (lowercase letters, digits, - and _, up to 96)");
        }
        let c = Capsule { name: String::from(name), size: s.uint("size").ok_or("a program's artefact has no `size`")?, blake3: s.bytes32("hash").ok_or("a program's artefact has no 32-byte `hash`")? };
        // Each name once (the set names a program by its name) and each capsule once (a program is received and kept by its BLAKE3).
        if capsules.iter().any(|o| o.name == c.name) {
            return Err("the release names a program twice");
        }
        if capsules.iter().any(|o| o.blake3 == c.blake3) {
            return Err("the release names the same capsule under two names");
        }
        capsules.push(c);
    }
    if capsules.is_empty() {
        return Err("the release carries none of ferros's programs for this board: an update of the kernel alone is not taken (docs/FLASHER.md \"The programs ride with the kernel\")");
    }
    let mut values: Vec<Capsule> = Vec::new();
    for s in sections.iter().filter(|s| s.name == "value" && s.text("board").is_none_or(|b| b == board)) {
        let name = s.text("name").ok_or("a board value has no `name`")?;
        // The allowlist: a release writes only under the scopes `system::VALUE_SCOPES` names, never an arbitrary vault name.
        if !crate::system::value_ok(name) {
            return Err("a board value's name is outside the scopes a release may write (system::VALUE_SCOPES)");
        }
        let v = Capsule { name: String::from(name), size: s.uint("size").ok_or("a board value has no `size`")?, blake3: s.bytes32("hash").ok_or("a board value has no 32-byte `hash`")? };
        if values.iter().any(|o| o.name == v.name) {
            return Err("the release names a board value twice");
        }
        values.push(v);
    }
    Ok(Offer { commit, built, production: is_production, size, blake3, capsules, values })
}

/// Whether `bytes` are the object the release names (`c`): its length and its BLAKE3. The one check a board value gets (a program is then checked as a capsule too).
pub fn is_object(c: &Capsule, bytes: &[u8]) -> bool {
    bytes.len() as u64 == c.size && blake3::hash(bytes).as_bytes() == &c.blake3
}

/// An AVB vbmeta's rollback index and the location the bootloader keeps it under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rollback {
    pub index: u64,
    pub location: u32,
}

/// The rollback index of a vbmeta image (its header first): libavb's header, its magic checked.
pub fn vbmeta_rollback(vb: &[u8]) -> Result<Rollback, &'static str> {
    // WHY the bound: the bytes are a partition's or a release's (external input); the header is 256 bytes and the fields read lie inside it.
    if vb.len() < 256 || &vb[0..4] != b"AVB0" {
        return Err("no AVB vbmeta header");
    }
    let index = u64::from_be_bytes(vb[112..120].try_into().unwrap());
    let location = u32::from_be_bytes(vb[124..128].try_into().unwrap());
    Ok(Rollback { index, location })
}

/// The rollback index of a whole partition image: its AVB footer in the last 64 bytes, the vbmeta where the footer says.
pub fn image_rollback(image: &[u8]) -> Result<Rollback, &'static str> {
    // WHY each bound: the footer's numbers are the image's (external input), read before anything trusts them; an offset or size outside the image would slice past it.
    if image.len() < 64 {
        return Err("shorter than an AVB footer");
    }
    let f = &image[image.len() - 64..];
    if &f[0..4] != b"AVBf" {
        return Err("no AVB footer in the image's last 64 bytes");
    }
    let off = u64::from_be_bytes(f[20..28].try_into().unwrap());
    let size = u64::from_be_bytes(f[28..36].try_into().unwrap());
    let len = image.len() as u64;
    if off >= len || size > len - off {
        return Err("the AVB footer names a vbmeta outside the image");
    }
    vbmeta_rollback(&image[off as usize..(off + size) as usize])
}

/// The image checked against the release's offer, the partition it goes to and the running image's rollback index: its length the release's and the partition's (the footer sits at the partition's end), its BLAKE3 the release's, its rollback index at the same location and not below the running one. Its rollback index when it passes.
pub fn check(offer: &Offer, image: &[u8], partition_bytes: u64, running: Rollback) -> Result<Rollback, &'static str> {
    if image.len() as u64 != offer.size {
        return Err("the image is not the length the release gives");
    }
    if partition_bytes != offer.size {
        return Err("the image is not the boot partition's length");
    }
    if blake3::hash(image).as_bytes() != &offer.blake3 {
        return Err("the image's BLAKE3 is not the release's");
    }
    let new = image_rollback(image)?;
    if new.location != running.location {
        return Err("the image's rollback index location is not the running image's");
    }
    if new.index < running.index {
        return Err("the image's rollback index is below the running image's (a downgrade the bootloader would refuse)");
    }
    Ok(new)
}

/// The boot partition of the slot not running (0 a, 1 b).
pub fn other_boot(running: u8) -> Option<&'static str> {
    match running {
        0 => Some("boot_b"),
        1 => Some("boot_a"),
        _ => None,
    }
}

/// A commit's first four bytes, G# hex, for the words the console and the page say.
pub fn commit_words(c: &[u8; 20]) -> alloc::string::String {
    alloc::format!("G#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use vsf::file_format::VsfSection;
    use vsf::types::VsfType;

    const TEST_SEED: [u8; 32] = [9; 32];
    const COMMIT: [u8; 20] = [0xC0; 20];
    const BUILT: [u8; 20] = [0xB1; 20];

    /// A test key's three halves, as the ferros key has them.
    /// The lattice half is fgtw's Falcon key told as scheme 3, and its egg a Falcon egg told as scheme 3: the verifier is one for both, and this key signs nothing but these tests, so the two arithmetics never meet under it (tools/flash signs a real release with the Spirix signer).
    fn signer(seed: &[u8; 32]) -> fgtw::pq::SigningBundle {
        fgtw::pq::SigningBundle::developer(seed, "FERROS_KIST_UPDATE_TEST")
    }

    fn key_of(seed: &[u8; 32]) -> fgtw::pq::KeyBundle {
        use fgtw::fleet::scheme;
        use fgtw::pq::FleetSigner;
        let b = signer(seed).bundle().unwrap();
        let half = |s: u8| b.pubkey(s).unwrap().to_vec();
        fgtw::pq::KeyBundle::new_within(alloc::vec![(scheme::ED25519, half(scheme::ED25519)), (scheme::FN_DSA_512_SPIRIX, half(scheme::FALCON512)), (scheme::SPHINCS_PLUS, half(scheme::SPHINCS_PLUS))], RELEASE_MASK).unwrap()
    }

    fn key() -> fgtw::pq::KeyBundle {
        key_of(&TEST_SEED)
    }

    /// `doc`, built with the release's egg slots, signed with every egg of `seed`'s test key.
    fn sign(doc: Vec<u8>, seed: &[u8; 32]) -> Vec<u8> {
        use fgtw::fleet::scheme;
        use fgtw::pq::FleetSigner;
        vsf::verification::sign_file_with(doc, |hash| {
            let mut eggs = signer(seed).eggs(hash, scheme::MASK_ALL);
            for e in &mut eggs {
                if e.scheme == scheme::FALCON512 {
                    e.scheme = scheme::FN_DSA_512_SPIRIX;
                }
            }
            eggs.sort_by_key(|e| e.scheme);
            eggs
        })
        .unwrap()
    }

    fn a(s: &str) -> VsfType {
        VsfType::a(vsf::Ascii::checked("text", s))
    }

    /// A release as tools/flash release.rs writes one: `release` (channel, commit), one `artefact` a file, signed over the whole file. A boot image (role 2) names `built`; `progs` adds each board's programs (role 3) as named.
    fn release_doc(seed: &[u8; 32], channel: &str, files: &[(u64, &str, &[u8])]) -> Vec<u8> {
        release_with(seed, channel, files, &[("husky", "init", b"init code"), ("akita", "init", b"init code"), ("husky", "display", b"display code"), ("akita", "display", b"display code")])
    }

    fn release_with(seed: &[u8; 32], channel: &str, files: &[(u64, &str, &[u8])], progs: &[(&str, &str, &[u8])]) -> Vec<u8> {
        release_values(seed, channel, files, progs, &[])
    }

    /// `release_with` and board values (`values`: board, name, bytes), each a `value` section as tools/flash release.rs writes one.
    fn release_values(seed: &[u8; 32], channel: &str, files: &[(u64, &str, &[u8])], progs: &[(&str, &str, &[u8])], values: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let public = ed25519_dalek::SigningKey::from_bytes(seed).verifying_key().to_bytes();
        let mut s = VsfSection::new("release");
        s.add_field("channel", a(channel));
        s.add_field("commit", VsfType::hs(COMMIT.to_vec()));
        let mut b = vsf::VsfBuilder::new().add_section_direct(s).signed_only_eggs(VsfType::ke(public.to_vec()), &fgtw::pq::reserve_eggs(RELEASE_MASK));
        let art = |role: u64, name: &str, board: &str, bytes: &[u8]| {
            let mut s = VsfSection::new("artefact");
            s.set_uint("role", role);
            s.add_field("name", a(name));
            if !board.is_empty() {
                s.add_field("board", a(board));
            }
            s.set_uint("size", bytes.len() as u64);
            s.add_field("hash", VsfType::hb(blake3::hash(bytes).as_bytes().to_vec()));
            if role == ROLE_BOOT {
                s.add_field("built", VsfType::hs(BUILT.to_vec()));
            }
            s
        };
        for (role, board, bytes) in files {
            b = b.add_section_direct(art(*role, "boot", board, bytes));
        }
        for (board, name, bytes) in progs {
            b = b.add_section_direct(art(ROLE_CAPSULE, name, board, bytes));
        }
        for (board, name, bytes) in values {
            let mut s = VsfSection::new("value");
            if !board.is_empty() {
                s.add_field("board", a(board));
            }
            s.add_field("name", a(name));
            s.set_uint("size", bytes.len() as u64);
            s.add_field("hash", VsfType::hb(blake3::hash(bytes).as_bytes().to_vec()));
            b = b.add_section_direct(s);
        }
        sign(b.build().unwrap(), seed)
    }

    /// The programs `release_doc` names for husky, as the offer reads them.
    fn husky_programs() -> Vec<Capsule> {
        [("init", &b"init code"[..]), ("display", &b"display code"[..])].iter().map(|(n, b)| Capsule { name: String::from(*n), size: b.len() as u64, blake3: *blake3::hash(b).as_bytes() }).collect()
    }

    /// A partition image of `blocks` 4 KiB blocks with a vbmeta at the start of its last block's predecessor and the footer in its last 64 bytes, as avb-footer lays one out.
    fn image(blocks: usize, index: u64, location: u32, fill: u8) -> Vec<u8> {
        let mut img = alloc::vec![fill; blocks << 12];
        let off = (blocks - 2) << 12;
        let vb = &mut img[off..off + 256];
        vb.fill(0);
        vb[0..4].copy_from_slice(b"AVB0");
        vb[112..120].copy_from_slice(&index.to_be_bytes());
        vb[124..128].copy_from_slice(&location.to_be_bytes());
        let n = img.len();
        let f = &mut img[n - 64..];
        f.fill(0);
        f[0..4].copy_from_slice(b"AVBf");
        f[20..28].copy_from_slice(&(off as u64).to_be_bytes());
        f[28..36].copy_from_slice(&256u64.to_be_bytes());
        img
    }

    #[test]
    fn a_release_read_for_its_board() {
        let img = image(4, 7, 1, 0x11);
        let doc = release_doc(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img), (ROLE_BOOT, "akita", b"other"), (0, "", b"tool")]);
        let o = release_for(&doc, "husky", true, &key()).unwrap();
        assert_eq!(o, Offer { commit: COMMIT, built: BUILT, production: true, size: img.len() as u64, blake3: *blake3::hash(&img).as_bytes(), capsules: husky_programs(), values: Vec::new() });
        assert_eq!(release_for(&doc, "akita", true, &key()).unwrap().size, 5);
        // A program with no board is every board's, beside the board's own.
        let doc = release_with(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)], &[("husky", "init", b"i"), ("", "ramps", b"r"), ("akita", "map", b"m")]);
        let names: Vec<String> = release_for(&doc, "husky", true, &key()).unwrap().capsules.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["init", "ramps"]);
        assert_eq!(release_for(&doc, "shiba", true, &key()), Err("the release has no boot image for this board"));
    }

    /// Another key, a changed byte, a development release on a production build, two images for a board: each refused.
    #[test]
    fn releases_refused() {
        let img = image(4, 7, 1, 0x11);
        let doc = release_doc(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)]);
        // The ferros key itself: a test key's release is another key's once the bundle is pinned, and no release at all is taken before.
        let pinned = if crate::native::FERROS_BUNDLE.is_empty() { "this build pins no bundle for the ferros key (native::FERROS_BUNDLE is not set yet), so it takes no release" } else { "the release is signed by another key than the ferros key" };
        assert_eq!(release(&doc, "husky", true), Err(pinned));
        assert_eq!(release_for(&doc, "husky", true, &key_of(&[8; 32])), Err("the release is signed by another key than the ferros key"));
        let mut bad = doc.clone();
        let at = bad.len() - 3;
        bad[at] ^= 1;
        assert_eq!(release_for(&bad, "husky", true, &key()), Err("the release's Ed25519 egg does not verify over its bytes"));
        let dev = release_doc(&TEST_SEED, "development", &[(ROLE_BOOT, "husky", &img)]);
        assert_eq!(release_for(&dev, "husky", true, &key()), Err("a release not of the production channel: a production build takes only those"));
        assert_eq!(release_for(&dev, "husky", false, &key()).unwrap().production, false);
        let two = release_doc(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img), (ROLE_BOOT, "husky", &img)]);
        assert_eq!(release_for(&two, "husky", true, &key()), Err("the release names two boot images for this board"));
        assert_eq!(release_for(b"not a release", "husky", true, &key()), Err("the release's header does not decode"));
    }

    /// A small document with the egg slots of `mask`, its eggs made by `eggs` from the file's hash.
    fn egg_doc(mask: fgtw::fleet::scheme::Mask, eggs: impl FnOnce(&[u8; 32]) -> Vec<vsf::eggs::Egg>) -> Vec<u8> {
        let public = ed25519_dalek::SigningKey::from_bytes(&TEST_SEED).verifying_key().to_bytes();
        let mut s = VsfSection::new("release");
        s.add_field("channel", a("production"));
        let doc = vsf::VsfBuilder::new().add_section_direct(s).signed_only_eggs(VsfType::ke(public.to_vec()), &fgtw::pq::reserve_eggs(mask)).build().unwrap();
        vsf::verification::sign_file_with(doc, eggs).unwrap()
    }

    /// The three eggs (owner, 2026-12-17: "make sure the sig is not one egg"): all three of the key's pass; one signed once, one short an egg, one whose lattice egg is the IEEE scheme's, one whose lattice or hash-based egg is another key's, each refused.
    #[test]
    fn every_egg_or_no_release() {
        use fgtw::fleet::scheme;
        use fgtw::pq::FleetSigner;
        // What `sign` makes: the key's own three.
        let three = |seed: &[u8; 32], hash: &[u8; 32]| {
            let mut eggs = signer(seed).eggs(hash, scheme::MASK_ALL);
            eggs.iter_mut().filter(|e| e.scheme == scheme::FALCON512).for_each(|e| e.scheme = scheme::FN_DSA_512_SPIRIX);
            eggs.sort_by_key(|e| e.scheme);
            eggs
        };
        assert_eq!(signed_by(&egg_doc(RELEASE_MASK, |h| three(&TEST_SEED, h)), &key()), Ok(()));
        // Signed once, as every release was before 2026-12-18: its Ed25519 signature is good, and it is not read.
        let public = ed25519_dalek::SigningKey::from_bytes(&TEST_SEED).verifying_key().to_bytes();
        let mut s = VsfSection::new("release");
        s.add_field("channel", a("production"));
        let once = vsf::verification::sign_file(vsf::VsfBuilder::new().add_section_direct(s).signature_ed25519(public, [0; 64]).build().unwrap(), &TEST_SEED).unwrap();
        assert_eq!(vsf::verification::verify_file_signature(&once), Ok(true));
        assert_eq!(signed_by(&once, &key()), Err("the release carries no egg list: one signed once (the form before 2026-12-18), or not signed, is not read"));
        let short = "the release's eggs do not all verify: it must carry an Ed25519, an FN-DSA-512 (Spirix) and an SLH-DSA signature, every one the ferros key's, and no other";
        // Two of the three, each good: the lattice egg left out, then the hash-based one.
        for mask in [(1 << scheme::ED25519) | (1 << scheme::SPHINCS_PLUS), (1 << scheme::ED25519) | (1 << scheme::FN_DSA_512_SPIRIX)] {
            let doc = egg_doc(mask, |h| three(&TEST_SEED, h).into_iter().filter(|e| scheme::covers(mask, 1 << e.scheme)).collect());
            assert_eq!(signed_by(&doc, &key()), Err(short), "mask {mask}");
        }
        // The lattice egg told as the IEEE scheme (vsf's 1): the bundle holds no key of that scheme.
        let ieee = egg_doc(scheme::MASK_ALL, |h| signer(&TEST_SEED).eggs(h, scheme::MASK_ALL));
        assert_eq!(signed_by(&ieee, &key()), Err(short));
        // The key's own Ed25519 egg beside another key's lattice egg, then another key's hash-based one.
        for theirs in [scheme::FN_DSA_512_SPIRIX, scheme::SPHINCS_PLUS] {
            let doc = egg_doc(RELEASE_MASK, |h| {
                let other = three(&[8; 32], h);
                three(&TEST_SEED, h).into_iter().zip(other).map(|(ours, other)| if ours.scheme == theirs { other } else { ours }).collect()
            });
            assert_eq!(signed_by(&doc, &key()), Err(short), "scheme {theirs}");
        }
    }

    /// The programs' refusals (2026-12-07): none for the board (an update of the kernel alone), a name twice, the same capsule under two names, a name that is not a vault name, a boot image naming no `built`. And the approve's subject moves with the image and with any program.
    #[test]
    fn programs_refused() {
        let img = image(4, 7, 1, 0x11);
        let none = release_with(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)], &[("akita", "init", b"i")]);
        assert!(release_for(&none, "husky", true, &key()).unwrap_err().contains("an update of the kernel alone is not taken"));
        let twice = release_with(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)], &[("husky", "init", b"i"), ("", "init", b"j")]);
        assert_eq!(release_for(&twice, "husky", true, &key()), Err("the release names a program twice"));
        let same = release_with(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)], &[("husky", "init", b"i"), ("husky", "map", b"i")]);
        assert_eq!(release_for(&same, "husky", true, &key()), Err("the release names the same capsule under two names"));
        let dotted = release_with(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)], &[("husky", "gpu.fw", b"i")]);
        assert!(release_for(&dotted, "husky", true, &key()).unwrap_err().contains("not a vault name"));
        let o = release_for(&release_doc(&TEST_SEED, "production", &[(ROLE_BOOT, "husky", &img)]), "husky", true, &key()).unwrap();
        let mut other = o.clone();
        other.capsules[1].blake3[0] ^= 1;
        assert_ne!(o.approve_id(), other.approve_id());
        let mut moved = o.clone();
        moved.blake3[0] ^= 1;
        assert_ne!(o.approve_id(), moved.approve_id());
    }

    /// Board values (2026-12-09), with made-up bytes: read for their board, in the release's order; none is a release as before, by its set id and its approve too; the approve moves with a value; a value's bytes are held to the release's BLAKE3; two names of the same bytes are one object to hand over; a name outside the allowed scopes, or twice, refuses the whole release.
    #[test]
    fn board_values_read_and_refused() {
        let img = image(4, 7, 1, 0x11);
        let files = [(ROLE_BOOT, "husky", &img[..])];
        let progs = [("husky", "init", &b"init code"[..]), ("husky", "camera", &b"camera code"[..])];
        let (fw, config) = (alloc::vec![0x5Au8; 86016], alloc::vec![0xC3u8; 972]);
        let doc = release_values(&TEST_SEED, "production", &files, &progs, &[("husky", "cam.tof.fw", &fw), ("husky", "cam.tof.config", &config), ("akita", "cam.leshen.init", b"not husky's"), ("", "cam.frame", b"every board's")]);
        let o = release_for(&doc, "husky", true, &key()).unwrap();
        let names: Vec<&str> = o.values.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["cam.tof.fw", "cam.tof.config", "cam.frame"]);
        assert_eq!(o.values[0], Capsule { name: String::from("cam.tof.fw"), size: 86016, blake3: *blake3::hash(&fw).as_bytes() });
        // The same release without them: the programs' own id, as a kernel from before reads it.
        let bare = release_for(&release_with(&TEST_SEED, "production", &files, &progs), "husky", true, &key()).unwrap();
        assert!(bare.values.is_empty());
        assert_eq!(bare.set_id(), crate::system::set_id(&bare.capsules));
        assert_ne!(o.set_id(), bare.set_id());
        assert_ne!(o.approve_id(), bare.approve_id());
        let mut other = o.clone();
        other.values[1].blake3[0] ^= 1;
        assert_ne!(o.approve_id(), other.approve_id());
        // A value's bytes: the release's, or refused (a changed byte, a cut one).
        assert!(is_object(&o.values[0], &fw));
        let mut tampered = fw.clone();
        tampered[100] ^= 1;
        assert!(!is_object(&o.values[0], &tampered));
        assert!(!is_object(&o.values[0], &fw[..fw.len() - 1]));
        // What is handed over: the programs, then each value's object once.
        let same = release_values(&TEST_SEED, "production", &files, &progs, &[("husky", "cam.a.pdma", b"one job"), ("husky", "cam.b.pdma", b"one job"), ("husky", "cam.tof.nvm", b"nvm")]);
        let o = release_for(&same, "husky", true, &key()).unwrap();
        assert_eq!(o.values.len(), 3);
        let carried: Vec<(&str, bool)> = o.carried().iter().map(|(c, v)| (c.name.as_str(), *v)).collect();
        assert_eq!(carried, [("init", false), ("camera", false), ("cam.a.pdma", true), ("cam.tof.nvm", true)]);
        assert_eq!(o.object(blake3::hash(b"nvm").as_bytes()).map(|c| c.name.as_str()), Some("cam.tof.nvm"));
        assert_eq!(o.object(&[0; 32]), None);
        // Outside the allowlist: a person's scope, a program's name, a reserved name, another driver's scope.
        for name in ["fgtw.identity_seed", "kists.list", "init", "ahau.verifier", "wifi.cred", "cam."] {
            let bad = release_values(&TEST_SEED, "production", &files, &progs, &[("husky", name, b"x")]);
            assert_eq!(release_for(&bad, "husky", true, &key()), Err("a board value's name is outside the scopes a release may write (system::VALUE_SCOPES)"), "{name}");
        }
        let twice = release_values(&TEST_SEED, "production", &files, &progs, &[("husky", "cam.tof.fw", b"a"), ("", "cam.tof.fw", b"b")]);
        assert_eq!(release_for(&twice, "husky", true, &key()), Err("the release names a board value twice"));
        // Another board's bad name is not this board's refusal: it is never read for it.
        let theirs = release_values(&TEST_SEED, "production", &files, &progs, &[("akita", "cam.tof.fw", b"a"), ("husky", "cam.tof.fw", b"b")]);
        assert_eq!(release_for(&theirs, "husky", true, &key()).unwrap().values.len(), 1);
    }

    #[test]
    fn rollback_read() {
        let img = image(4, 0x1234, 2, 0);
        assert_eq!(image_rollback(&img), Ok(Rollback { index: 0x1234, location: 2 }));
        let mut no_footer = img.clone();
        let n = no_footer.len();
        no_footer[n - 64] = b'X';
        assert_eq!(image_rollback(&no_footer), Err("no AVB footer in the image's last 64 bytes"));
        let mut far = img.clone();
        far[n - 64 + 20..n - 64 + 28].copy_from_slice(&(n as u64).to_be_bytes());
        assert_eq!(image_rollback(&far), Err("the AVB footer names a vbmeta outside the image"));
        let mut long = img.clone();
        long[n - 64 + 28..n - 64 + 36].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(image_rollback(&long), Err("the AVB footer names a vbmeta outside the image"));
        assert_eq!(image_rollback(&[0; 63]), Err("shorter than an AVB footer"));
        assert_eq!(vbmeta_rollback(&[0; 256]), Err("no AVB vbmeta header"));
    }

    /// The image's checks: length, partition, BLAKE3, location, the index against the running one (equal passes, higher passes, lower is refused).
    #[test]
    fn image_checks() {
        let img = image(4, 7, 1, 0x22);
        let offer = Offer { commit: COMMIT, built: BUILT, production: true, size: img.len() as u64, blake3: *blake3::hash(&img).as_bytes(), capsules: husky_programs(), values: Vec::new() };
        let part = img.len() as u64;
        assert_eq!(check(&offer, &img, part, Rollback { index: 7, location: 1 }), Ok(Rollback { index: 7, location: 1 }));
        assert_eq!(check(&offer, &img, part, Rollback { index: 3, location: 1 }), Ok(Rollback { index: 7, location: 1 }));
        assert_eq!(check(&offer, &img, part, Rollback { index: 8, location: 1 }), Err("the image's rollback index is below the running image's (a downgrade the bootloader would refuse)"));
        assert_eq!(check(&offer, &img, part, Rollback { index: 7, location: 0 }), Err("the image's rollback index location is not the running image's"));
        assert_eq!(check(&offer, &img, part + 4096, Rollback { index: 7, location: 1 }), Err("the image is not the boot partition's length"));
        assert_eq!(check(&offer, &img[..img.len() - 1], part, Rollback { index: 7, location: 1 }), Err("the image is not the length the release gives"));
        let mut changed = img.clone();
        changed[5] ^= 1;
        assert_eq!(check(&offer, &changed, part, Rollback { index: 7, location: 1 }), Err("the image's BLAKE3 is not the release's"));
    }

    #[test]
    fn slots_and_words() {
        assert_eq!(other_boot(0), Some("boot_b"));
        assert_eq!(other_boot(1), Some("boot_a"));
        assert_eq!(other_boot(0xFF), None);
        assert_eq!(commit_words(&[0xAB; 20]), "G#ABABABAB");
    }
}
