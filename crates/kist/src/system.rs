//! The system's programs ride with the kernel (docs/FLASHER.md "The programs ride with the kernel"; the gap found 2026-12-07 on the owner's Pro after its first update, Zil to Zilor: the updater wrote the boot image alone, and the release's programs, kept in the vault under their plain names, stayed the old ones, so a fix that needs the kernel, init, gpu and pcie1 together could not land).
//!
//! The shape, one code for the kernel and the host tools, host-tested here:
//! - **Kept once, by BLAKE3.** Each system capsule is one object in the kernel's vault at its content address (the kernel's place `OBJECTS` and the capsule's BLAKE3, kvault `object_put`, in pieces under a manifest that holds the same BLAKE3): two releases naming the same bytes share one object, so a program unchanged between them is neither sent nor stored twice (`wanted`).
//! - **A set per boot slot.** The programs a release names for the board (name and BLAKE3), the commit its kernel was built at and the release's own, one VSF document kept under the boot slot its kernel was written to (`slot_key`): the per-release manifest. A boot starts the set of the slot it came from, and only when that set names this kernel's own commit (`choose`), so the bootloader's fallback to the other slot starts the other kernel with its own set, never a mix.
//! - **The plain names** (`init`, `display`, ... as the install door stores them, the way every device was installed until this change): what a boot starts when its slot has no set, or its set is another kernel's (a device installed by the door, a kernel from before this change, a reload, a handoff with no slot).
//! - **Board values ride the same way** (2026-12-09, docs/FLASHER.md "Board values"): the files a driver reads from the vault and nothing on a production device can put there (the laser ranger's firmware and buffers, `cam.tof.*`), each named by its vault name and its BLAKE3 in the release, kept as an object at that BLAKE3 beside the capsules and named by the slot's set. A boot on a set reads a name its set names from that object (kernel process.rs `store_route`, system.rs `get`), so a fallback to the other slot reads the other set's bytes, and no update writes over a plain name. Only a name under `VALUE_SCOPES` may come this way (`value_ok`).
//! - **The drop.** Once a boot of the slot an update wrote has marked itself successful, the other slot's set goes, every object no remaining set names (`unreferenced`), and the plain names the running set replaces: dropped means unreferenced, as the vault does it. Until then the old set and the plain names stay whole, the fallback's.

use crate::update::Capsule;
use alloc::string::String;
use alloc::vec::Vec;

/// The kernel's place for the objects: a reserved name (a leading NUL: never listed, never a process's), device class (sealed under the device's key, as the plain names are), the capsule's 32 bytes after it.
pub const OBJECTS: &str = "\0system.capsule.";

/// The name a boot slot's set is kept under (0 a, 1 b), reserved and device class as `OBJECTS`.
pub fn slot_key(slot: u8) -> Option<&'static str> {
    match slot {
        0 => Some("\0system.slot.a"),
        1 => Some("\0system.slot.b"),
        _ => None,
    }
}

/// The programs a production release carries (tools/production-capsules.sh `SET`; `the_names_are_the_production_set` holds the two together): the plain names a device installed by the door may hold, which an update must bring again (`missing`). A set's own names stand in for these once a slot has one.
pub const NAMES: [&str; 22] = ["init", "display", "touch", "ahau", "map", "usb", "pcie1", "ip", "sensors", "nfc", "bt", "modem", "fgtw", "gpu", "kists", "gps", "audio", "camera", "torch", "wallgen", "ramps", "icons"];

/// A program's name as the vault keeps it: lowercase letters, digits, `-` and `_`, up to 96 bytes (a scope's name has a dot, a reserved one a NUL: neither is a program's).
/// WHY the bound: the name comes from a release (signed, but still bytes from a host) and becomes a vault name, whose names list keeps it as ASCII text; 96 is the longest name the vault takes from a process (kernel process.rs `vault_name`).
pub fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 96 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The scopes of the vault a release's board value may be named under (kernel process.rs `STORES`): the camera driver's alone, to start.
/// A release names a value by its full vault name, so this list is all a release can reach: no person's name (their scopes are not here), no reserved name (a leading NUL), no program's (a program's name has no dot).
pub const VALUE_SCOPES: [&str; 1] = ["cam."];

/// The kernel's own values a release may carry, each a plain vault name the kernel itself reads, the same on every board: the time zones (kernel zone.rs, made by tools/tzvsf; owner, 2026-12-17: "Can't be having someone flash a new OS, mint an identity, then get a blank screen").
/// None is a program's name (`the_kernel_values_are_no_programs`), so a set's names still never meet.
pub const VALUE_NAMES: [&str; 1] = ["zones"];

/// A board value's name as a release may give it: one of `VALUE_NAMES` whole, or one of `VALUE_SCOPES`, then a name within it of lowercase letters, digits, `.`, `-` and `_`, up to 96 bytes.
/// WHY the bound: the name comes from a release (signed, but still bytes from a host) and is compared with the names a process asks its scope for, which the kernel holds to 96 bytes of printable ASCII (process.rs `store_forward`).
pub fn value_ok(name: &str) -> bool {
    VALUE_NAMES.contains(&name) || VALUE_SCOPES.iter().any(|p| name.strip_prefix(p).is_some_and(|rel| !rel.is_empty() && rel.len() <= 96 && rel.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'_')))
}

/// A set of programs as one id: BLAKE3 derived over each program's name and capsule in name order, so the same programs give the same id whatever order a release lists them in. The device's running set and a release's are compared by it (the door's Read [15], the window's "up to date").
pub fn set_id(capsules: &[Capsule]) -> [u8; 32] {
    let mut sorted: Vec<&Capsule> = capsules.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut h = blake3::Hasher::new_derive_key("ferros 2026-12-07 system set");
    for c in sorted {
        // The name's length first: no two lists hash alike by moving a byte across a boundary.
        h.update(&(c.name.len() as u64).to_le_bytes());
        h.update(c.name.as_bytes());
        h.update(&c.blake3);
    }
    *h.finalize().as_bytes()
}

/// A set's id with its board values (`values`): `set_id` itself when there are none, so a set from before them, and a kernel from before them, name the same programs by the same id; else the programs' id and each value's name and BLAKE3 in name order, derived again.
/// The update's approve names this id (update.rs `approve_id`), so it names the values with the programs.
pub fn set_id_with(capsules: &[Capsule], values: &[Capsule]) -> [u8; 32] {
    let programs = set_id(capsules);
    if values.is_empty() {
        return programs;
    }
    let mut sorted: Vec<&Capsule> = values.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut h = blake3::Hasher::new_derive_key("ferros 2026-12-09 system set with board values");
    h.update(&programs);
    for v in sorted {
        h.update(&(v.name.len() as u64).to_le_bytes());
        h.update(v.name.as_bytes());
        h.update(&v.blake3);
    }
    *h.finalize().as_bytes()
}

/// One boot slot's set: the kernel it was released with, the release, its programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    /// The slot it is bound to (0 a, 1 b).
    pub slot: u8,
    /// The commit the slot's kernel was built at (the release's boot artefact `built`, what that kernel stamps: kernel update.rs `COMMIT`).
    pub kernel: [u8; 20],
    /// The release's own commit.
    pub release: [u8; 20],
    pub capsules: Vec<Capsule>,
    /// The release's board values for the board (`value_ok` names, each once; two names may hold the same bytes): empty for a release with none, and in a set written before them.
    pub values: Vec<Capsule>,
}

const SET: &str = "system_set";
const PROGRAM: &str = "program";
const VALUE: &str = "value";

impl Set {
    /// The object `name` names, if the set has it: a program's capsule, or a board value (their names never meet: a value's has a dot, or is one of `VALUE_NAMES`).
    pub fn blake3_of(&self, name: &str) -> Option<[u8; 32]> {
        self.capsules.iter().chain(&self.values).find(|c| c.name == name).map(|c| c.blake3)
    }

    /// Whether `name` is one of the set's board values.
    pub fn names_value(&self, name: &str) -> bool {
        self.values.iter().any(|v| v.name == name)
    }

    /// Whether the set names the object at `addr`, as a capsule or a value.
    pub fn holds(&self, addr: &[u8]) -> bool {
        self.capsules.iter().chain(&self.values).any(|c| &c.blake3[..] == addr)
    }

    pub fn id(&self) -> [u8; 32] {
        set_id_with(&self.capsules, &self.values)
    }

    /// The set as its document (the kernel keeps it under `slot_key`): a section `system_set` (`slot`, `kernel` and `release` as `hs`), then a section `program` each (`name` ASCII, `size`, `hash` the BLAKE3 as `hb`), then a section `value` each board value (the same three fields), stamped `now` (Eagle time, oscillations).
    pub fn document(&self, now: i64) -> Option<Vec<u8>> {
        use vsf::file_format::VsfSection;
        use vsf::VsfType;
        let mut s = VsfSection::new(SET);
        s.set_uint("slot", self.slot as u64);
        s.add_field("kernel", VsfType::hs(self.kernel.to_vec()));
        s.add_field("release", VsfType::hs(self.release.to_vec()));
        let mut b = vsf::VsfBuilder::new().creation_time_oscillations(now).provenance_only().add_section_direct(s);
        for c in &self.capsules {
            let mut p = VsfSection::new(PROGRAM);
            p.add_field("name", VsfType::a(vsf::Ascii::new(c.name.clone()).ok()?));
            p.set_uint("size", c.size);
            p.add_field("hash", VsfType::hb(c.blake3.to_vec()));
            b = b.add_section_direct(p);
        }
        for v in &self.values {
            let mut p = VsfSection::new(VALUE);
            p.add_field("name", VsfType::a(vsf::Ascii::new(v.name.clone()).ok()?));
            p.set_uint("size", v.size);
            p.add_field("hash", VsfType::hb(v.blake3.to_vec()));
            b = b.add_section_direct(p);
        }
        b.build().ok()
    }

    /// A set from its document: refused unless every field is whole, the slot a slot, each name a program's and each name and capsule once.
    pub fn read(doc: &[u8]) -> Result<Set, &'static str> {
        use vsf::file_format::VsfHeader;
        let (h, end) = VsfHeader::decode_strict(doc).map_err(|_| "a set's header does not decode")?;
        let sections = h.sections(doc, end).map_err(|_| "a set's sections do not decode")?;
        let s = sections.iter().find(|s| s.name == SET).ok_or("a set with no `system_set` section")?;
        let slot = match s.uint("slot") {
            Some(0) => 0,
            Some(1) => 1,
            _ => return Err("a set's slot is not a or b"),
        };
        let commit = |name: &str| s.bytes(name).and_then(|b| <[u8; 20]>::try_from(b).ok());
        let kernel = commit("kernel").ok_or("a set with no 20-byte `kernel`")?;
        let release = commit("release").ok_or("a set with no 20-byte `release`")?;
        let mut capsules: Vec<Capsule> = Vec::new();
        for p in sections.iter().filter(|p| p.name == PROGRAM) {
            let name = p.text("name").filter(|n| name_ok(n)).ok_or("a set's program has no name a program may have")?;
            let c = Capsule { name: String::from(name), size: p.uint("size").ok_or("a set's program has no `size`")?, blake3: p.bytes32("hash").ok_or("a set's program has no 32-byte `hash`")? };
            if capsules.iter().any(|o| o.name == c.name || o.blake3 == c.blake3) {
                return Err("a set names a program or a capsule twice");
            }
            capsules.push(c);
        }
        if capsules.is_empty() {
            return Err("a set with no programs");
        }
        let mut values: Vec<Capsule> = Vec::new();
        for p in sections.iter().filter(|p| p.name == VALUE) {
            let name = p.text("name").filter(|n| value_ok(n)).ok_or("a set's board value has no name a release may write")?;
            let v = Capsule { name: String::from(name), size: p.uint("size").ok_or("a set's board value has no `size`")?, blake3: p.bytes32("hash").ok_or("a set's board value has no 32-byte `hash`")? };
            if values.iter().any(|o| o.name == v.name) {
                return Err("a set names a board value twice");
            }
            values.push(v);
        }
        Ok(Set { slot, kernel, release, capsules, values })
    }
}

/// What a boot starts its programs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The set bound to the slot this boot came from, which names this kernel.
    Set,
    /// The plain names, and why.
    Plain(&'static str),
}

/// The boot's choice: the set bound to the slot it came from (`bound`, read from `slot_key(booted)`; None when there is none, Some(Err) when one does not read), and only when it names this kernel's commit. Zeros (a development build that named none) never match a set.
pub fn choose(bound: Option<&Result<Set, &'static str>>, booted: Option<u8>, commit: &[u8; 20]) -> Choice {
    let Some(slot) = booted.filter(|&s| s < 2) else { return Choice::Plain("the slot this boot came from is not known (a reload or a handoff)") };
    if commit == &[0; 20] {
        return Choice::Plain("this kernel names no commit (a development build)");
    }
    match bound {
        None => Choice::Plain("no set is bound to this slot (installed by the door, or written by a kernel from before sets)"),
        Some(Err(_)) => Choice::Plain("this slot's set does not read"),
        Some(Ok(s)) if s.slot != slot => Choice::Plain("this slot's set names the other slot"),
        Some(Ok(s)) if &s.kernel != commit => Choice::Plain("this slot's set was released with another kernel (the slot was written since by other means)"),
        Some(Ok(_)) => Choice::Set,
    }
}

/// Where a program the device holds already lies: an object at its address, or a plain name whose value is that capsule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    Object,
    Plain(String),
}

/// Each of the release's programs (`capsules`) with what the device holds of it (`held(capsule)`: the object, a plain name of the same bytes, or nothing): the ones with nothing are the programs to send.
pub fn wanted<'a>(capsules: &'a [Capsule], mut held: impl FnMut(&Capsule) -> Option<Held>) -> Vec<(&'a Capsule, Option<Held>)> {
    capsules.iter().map(|c| (c, held(c))).collect()
}

/// The first program the device needs (`needs`: the running set's names, or the plain names of `NAMES` it holds) that the release does not carry.
pub fn missing<'a>(capsules: &[Capsule], needs: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    needs.into_iter().find(|n| !capsules.iter().any(|c| c.name == *n))
}

/// One thing a boot should hold and does not (`lacking`): its name, and its BLAKE3 when the running set names one (a boot on the plain names knows the name alone, and learns the BLAKE3 from a release).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lack {
    pub name: String,
    pub blake3: Option<[u8; 32]>,
}

/// What a boot lacks of what it should hold (owner, 2026-12-17: "Can't be having someone flash a new OS, mint an identity, then get a blank screen"), in the set's or the lists' order.
/// On a set (`set`): each program and value it names whose object the vault does not hold whole (`object`). On the plain names: each of `NAMES` and `VALUE_NAMES` that is not among the vault's names (`plain`); a board's scoped values are not known there without a release.
pub fn lacking(set: Option<&Set>, plain: &[String], mut object: impl FnMut(&Capsule) -> bool) -> Vec<Lack> {
    match set {
        Some(s) => s.capsules.iter().chain(&s.values).filter(|c| !object(c)).map(|c| Lack { name: c.name.clone(), blake3: Some(c.blake3) }).collect(),
        None => NAMES.iter().chain(&VALUE_NAMES).filter(|n| !plain.iter().any(|k| k == *n)).map(|n| Lack { name: String::from(*n), blake3: None }).collect(),
    }
}

/// What a heal takes from a release or a set (`capsules`, `values`) for a device that lacks `lacks`: each object once, with whether it is a value, in the release's order.
/// An entry is taken when a lack has its name, and its BLAKE3 too when the lack names one (a boot on a set takes only the bytes its set names, never another release's under the same name).
pub fn heal<'a>(lacks: &[Lack], capsules: &'a [Capsule], values: &'a [Capsule]) -> Vec<(&'a Capsule, bool)> {
    let mut out: Vec<(&Capsule, bool)> = Vec::new();
    for (c, value) in capsules.iter().map(|c| (c, false)).chain(values.iter().map(|v| (v, true))) {
        if lacks.iter().any(|l| l.name == c.name && l.blake3.is_none_or(|h| h == c.blake3)) && !out.iter().any(|(o, _)| o.blake3 == c.blake3) {
            out.push((c, value));
        }
    }
    out
}

/// The lacked names a healed object answers (`heal`'s rule): every name of `lacks` the release or set gives these bytes, since two names may hold the same bytes and a boot on the plain names keeps each under its own.
pub fn heal_names<'a>(lacks: &'a [Lack], capsules: &[Capsule], values: &[Capsule], blake3: &[u8; 32]) -> Vec<&'a str> {
    lacks.iter().filter(|l| l.blake3.is_none_or(|h| &h == blake3) && capsules.iter().chain(values).any(|c| c.name == l.name && &c.blake3 == blake3)).map(|l| l.name.as_str()).collect()
}

/// The objects (`objects`, 32 bytes each, the vault's list) that none of `sets` names, as a capsule or as a board value.
pub fn unreferenced(objects: &[u8], sets: &[&Set]) -> Vec<[u8; 32]> {
    objects.chunks_exact(32).filter(|a| !sets.iter().any(|s| s.holds(a))).map(|a| <[u8; 32]>::try_from(a).unwrap()).collect()
}

/// The count of programs in the developer's words ("ferros's programs: A#12 of A#22"): the update's state, the bridge's, the window's log. The glass and the window's screen say the same in their own number forms.
pub fn programs_words(done: u64, all: u64) -> String {
    alloc::format!("ferros's programs: A#{done} of A#{all}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(name: &str, fill: u8) -> Capsule {
        Capsule { name: String::from(name), size: 3, blake3: [fill; 32] }
    }

    fn set(slot: u8, kernel: u8, caps: &[Capsule]) -> Set {
        Set { slot, kernel: [kernel; 20], release: [0xEE; 20], capsules: caps.to_vec(), values: Vec::new() }
    }

    /// A set written and read back the same; a document that is not one refused, a slot past b, a name twice, a name not a program's.
    #[test]
    fn a_set_read_back() {
        let s = set(1, 0xAB, &[cap("init", 1), cap("display", 2)]);
        let doc = s.document(0).unwrap();
        assert_eq!(Set::read(&doc), Ok(s.clone()));
        assert!(Set::read(b"not a set").is_err());
        assert_eq!(Set::read(&set(2, 0xAB, &[cap("init", 1)]).document(0).unwrap()), Err("a set's slot is not a or b"));
        assert_eq!(Set::read(&set(0, 0xAB, &[cap("init", 1), cap("init", 2)]).document(0).unwrap()), Err("a set names a program or a capsule twice"));
        assert_eq!(Set::read(&set(0, 0xAB, &[cap("init", 1), cap("map", 1)]).document(0).unwrap()), Err("a set names a program or a capsule twice"));
        assert_eq!(Set::read(&set(0, 0xAB, &[]).document(0).unwrap()), Err("a set with no programs"));
        assert!(set(0, 0xAB, &[cap("Init", 1)]).document(0).is_some_and(|d| Set::read(&d).is_err()));
        assert_eq!(s.blake3_of("display"), Some([2; 32]));
        assert_eq!(s.blake3_of("map"), None);
    }

    /// The id: the same programs in any order are one id; a changed capsule or name is another.
    #[test]
    fn the_id_is_the_programs() {
        let a = [cap("init", 1), cap("display", 2)];
        let b = [cap("display", 2), cap("init", 1)];
        assert_eq!(set_id(&a), set_id(&b));
        assert_ne!(set_id(&a), set_id(&[cap("init", 1), cap("display", 3)]));
        assert_ne!(set_id(&a), set_id(&[cap("init", 1), cap("map", 2)]));
        assert_ne!(set_id(&a), set_id(&a[..1]));
    }

    /// The bind-at-boot choice: the set of the slot booted when it names this kernel; the plain names for no slot, a development kernel, no set, a set that does not read, one naming the other slot or another kernel.
    #[test]
    fn the_boot_chooses_its_slots_set() {
        let me = [0xAB; 20];
        let bound = Ok(set(1, 0xAB, &[cap("init", 1)]));
        assert_eq!(choose(Some(&bound), Some(1), &me), Choice::Set);
        assert!(matches!(choose(Some(&bound), None, &me), Choice::Plain(w) if w.contains("not known")));
        assert!(matches!(choose(Some(&bound), Some(1), &[0; 20]), Choice::Plain(w) if w.contains("no commit")));
        assert!(matches!(choose(None, Some(1), &me), Choice::Plain(w) if w.contains("no set")));
        assert!(matches!(choose(Some(&Err("x")), Some(1), &me), Choice::Plain(w) if w.contains("does not read")));
        assert!(matches!(choose(Some(&bound), Some(0), &me), Choice::Plain(w) if w.contains("other slot")));
        assert!(matches!(choose(Some(&bound), Some(1), &[0xAC; 20]), Choice::Plain(w) if w.contains("another kernel")));
    }

    /// The fallback: an update wrote slot b with the new kernel and its set, slot a keeps the old kernel's. The new kernel booted from b starts the new set; the bootloader's fallback to a starts the old kernel, which finds its own set there, never b's.
    #[test]
    fn the_fallback_chooses_the_old_set() {
        let (old_k, new_k) = ([0x01; 20], [0x02; 20]);
        let a = Ok(Set { kernel: old_k, ..set(0, 0, &[cap("init", 1), cap("gpu", 2)]) });
        let b = Ok(Set { kernel: new_k, ..set(1, 0, &[cap("init", 3), cap("gpu", 2)]) });
        let bound = |slot: u8| if slot == 0 { &a } else { &b };
        assert_eq!(choose(Some(bound(1)), Some(1), &new_k), Choice::Set);
        assert_eq!(choose(Some(bound(0)), Some(0), &old_k), Choice::Set);
        assert_eq!(a.as_ref().unwrap().blake3_of("init"), Some([1; 32]));
        // A kernel from before sets in slot a (the Pro's first update): it reads plain names whatever is bound, and a kernel with sets finds no set for slot a and takes them too.
        assert!(matches!(choose(None, Some(0), &old_k), Choice::Plain(_)));
    }

    /// The dedupe: a program held as an object or as a plain name of the same bytes is not sent; only the changed one is.
    #[test]
    fn only_what_changed_is_sent() {
        let release = [cap("init", 1), cap("gpu", 2), cap("pcie1", 3)];
        let w = wanted(&release, |c| match c.blake3[0] {
            1 => Some(Held::Object),
            2 => Some(Held::Plain(String::from("gpu"))),
            _ => None,
        });
        let send: Vec<&str> = w.iter().filter(|(_, h)| h.is_none()).map(|(c, _)| c.name.as_str()).collect();
        assert_eq!(send, ["pcie1"]);
        assert_eq!(w[1].1, Some(Held::Plain(String::from("gpu"))));
    }

    /// A release lacking a program the device runs is found before anything is sent.
    #[test]
    fn a_missing_program_is_found() {
        let release = [cap("init", 1), cap("gpu", 2)];
        assert_eq!(missing(&release, ["init", "gpu"]), None);
        assert_eq!(missing(&release, ["init", "gpu", "pcie1"]), Some("pcie1"));
    }

    /// The drop: an object no remaining set names goes; one the running set shares with the old one stays.
    #[test]
    fn the_drop_takes_only_the_unreferenced() {
        let running = set(1, 2, &[cap("init", 3), cap("gpu", 2)]);
        let mut objects = Vec::new();
        for f in [1u8, 2, 3, 9] {
            objects.extend_from_slice(&[f; 32]);
        }
        assert_eq!(unreferenced(&objects, &[&running]), [[1; 32], [9; 32]]);
        assert_eq!(unreferenced(&objects, &[&running, &set(0, 1, &[cap("init", 1)])]), [[9; 32]]);
    }

    /// Board values (2026-12-09): only a name under an allowed scope; a set keeps them and reads them back; its id is the programs' alone with none and moves with any value; a value's object is referenced as a capsule's is; a name twice or outside the scopes is refused when read.
    #[test]
    fn board_values_ride_in_the_set() {
        assert!(value_ok("cam.tof.fw") && value_ok("cam.boitata.init.full") && value_ok("cam.frame"));
        assert!(!value_ok("cam.") && !value_ok("cam") && !value_ok("init") && !value_ok("fgtw.identity_seed") && !value_ok("ahau.verifier") && !value_ok("kists.list") && !value_ok("\0system.slot.a") && !value_ok("cam.Tof") && !value_ok("cam.a/b") && !value_ok("xcam.tof.fw"));
        assert!(value_ok(&alloc::format!("cam.{}", "a".repeat(96))) && !value_ok(&alloc::format!("cam.{}", "a".repeat(97))));
        let caps = [cap("init", 1), cap("camera", 2)];
        let vals = [cap("cam.tof.fw", 7), cap("cam.tof.config", 8)];
        let plain = set(1, 0xAB, &caps);
        let with = Set { values: vals.to_vec(), ..plain.clone() };
        assert_eq!(Set::read(&with.document(0).unwrap()), Ok(with.clone()));
        assert_eq!(plain.id(), set_id(&caps));
        assert_eq!(set_id_with(&caps, &[]), set_id(&caps));
        assert_ne!(with.id(), plain.id());
        assert_eq!(with.id(), set_id_with(&caps, &[vals[1].clone(), vals[0].clone()]));
        assert_ne!(with.id(), set_id_with(&caps, &[cap("cam.tof.fw", 9), vals[1].clone()]));
        assert_ne!(with.id(), set_id_with(&caps, &vals[..1]));
        assert_eq!(with.blake3_of("cam.tof.fw"), Some([7; 32]));
        assert_eq!(with.blake3_of("camera"), Some([2; 32]));
        assert!(with.names_value("cam.tof.config") && !with.names_value("camera") && !plain.names_value("cam.tof.fw"));
        // Two names of the same bytes share one object; the drop keeps it while either set names it.
        let shared = Set { values: alloc::vec![cap("cam.a.pdma", 7), cap("cam.b.pdma", 7)], ..plain.clone() };
        assert_eq!(Set::read(&shared.document(0).unwrap()), Ok(shared.clone()));
        let mut objects = Vec::new();
        for f in [1u8, 2, 7, 8, 9] {
            objects.extend_from_slice(&[f; 32]);
        }
        assert_eq!(unreferenced(&objects, &[&with]), [[9; 32]]);
        assert_eq!(unreferenced(&objects, &[&plain]), [[7; 32], [8; 32], [9; 32]]);
        assert_eq!(unreferenced(&objects, &[&plain, &shared]), [[8; 32], [9; 32]]);
        let twice = Set { values: alloc::vec![cap("cam.tof.fw", 7), cap("cam.tof.fw", 8)], ..plain.clone() };
        assert_eq!(Set::read(&twice.document(0).unwrap()), Err("a set names a board value twice"));
        let outside = Set { values: alloc::vec![cap("fgtw.chain", 7)], ..plain.clone() };
        assert_eq!(Set::read(&outside.document(0).unwrap()), Err("a set's board value has no name a release may write"));
    }

    #[test]
    fn names_and_words() {
        assert!(name_ok("pcie1") && name_ok("gnss_kepler") && name_ok("a-b"));
        assert!(!name_ok("") && !name_ok("gpu.fw") && !name_ok("Init") && !name_ok("\0x"));
        assert!(!name_ok(&"a".repeat(97)) && name_ok(&"a".repeat(96)));
        assert!(NAMES.iter().all(|n| name_ok(n)));
        assert_eq!(slot_key(0), Some("\0system.slot.a"));
        assert_eq!(slot_key(2), None);
        assert_eq!(programs_words(12, 22), "ferros's programs: A#12 of A#22");
    }

    /// `NAMES` is tools/production-capsules.sh's set, name for name.
    /// What a boot lacks (2026-12-17): on the plain names, the programs and the kernel's values the vault does not name, by name alone; on a set, what it names and the vault holds no object of, with its BLAKE3; a whole device lacks nothing either way.
    #[test]
    fn a_boot_knows_what_it_lacks() {
        let all: Vec<String> = NAMES.iter().chain(&VALUE_NAMES).map(|n| String::from(*n)).collect();
        assert_eq!(lacking(None, &all, |_| false), []);
        let some: Vec<String> = all.iter().filter(|n| !["wallgen", "icons", "zones"].contains(&n.as_str())).cloned().collect();
        let l = lacking(None, &some, |_| true);
        assert_eq!(l.iter().map(|l| (l.name.as_str(), l.blake3)).collect::<Vec<_>>(), [("wallgen", None), ("icons", None), ("zones", None)]);
        let s = Set { values: alloc::vec![cap("zones", 7)], ..set(0, 1, &[cap("init", 1), cap("wallgen", 2)]) };
        assert_eq!(lacking(Some(&s), &[], |_| true), []);
        assert_eq!(lacking(Some(&s), &all, |c| c.name == "init"), [Lack { name: String::from("wallgen"), blake3: Some([2; 32]) }, Lack { name: String::from("zones"), blake3: Some([7; 32]) }]);
    }

    /// A heal (2026-12-17) takes from a release only what is lacked, each object once; a lack that names a BLAKE3 takes those bytes alone; every lacked name of the same bytes is answered by the one object.
    #[test]
    fn a_heal_takes_what_is_lacked() {
        let lack = |n: &str, h: Option<u8>| Lack { name: String::from(n), blake3: h.map(|f| [f; 32]) };
        let caps = [cap("init", 1), cap("wallgen", 2), cap("icons", 3)];
        let vals = [cap("zones", 7), cap("cam.a.pdma", 9), cap("cam.b.pdma", 9)];
        let plain = [lack("wallgen", None), lack("zones", None), lack("torch", None)];
        assert_eq!(heal(&plain, &caps, &vals), [(&caps[1], false), (&vals[0], true)]);
        assert_eq!(heal_names(&plain, &caps, &vals, &[7; 32]), ["zones"]);
        assert_eq!(heal(&[], &caps, &vals), []);
        let on_set = [lack("icons", Some(3)), lack("wallgen", Some(8)), lack("cam.a.pdma", Some(9)), lack("cam.b.pdma", Some(9))];
        assert_eq!(heal(&on_set, &caps, &vals), [(&caps[2], false), (&vals[1], true)]);
        assert_eq!(heal_names(&on_set, &caps, &vals, &[9; 32]), ["cam.a.pdma", "cam.b.pdma"]);
        assert_eq!(heal_names(&on_set, &caps, &vals, &[2; 32]), [] as [&str; 0]);
    }

    /// The kernel's own values (2026-12-17): each whole name is a value's and no program's, nothing near it is, and a set keeps one and reads it back beside a scoped one.
    #[test]
    fn the_kernel_values_are_no_programs() {
        for v in VALUE_NAMES {
            assert!(value_ok(v) && !NAMES.contains(&v), "{v}");
        }
        assert!(!value_ok("zones.x") && !value_ok("zone") && !value_ok("zoness"));
        let with = Set { values: alloc::vec![cap("zones", 7), cap("cam.tof.fw", 8)], ..set(0, 1, &[cap("init", 1)]) };
        let back = Set::read(&with.document(0).unwrap()).unwrap();
        assert_eq!(back.blake3_of("zones"), Some(cap("zones", 7).blake3));
        assert!(back.names_value("zones"));
    }

    #[test]
    fn the_names_are_the_production_set() {
        let script = include_str!("../../../tools/production-capsules.sh");
        let line = script.lines().find(|l| l.starts_with("SET=(")).unwrap();
        let set: Vec<&str> = line.trim_start_matches("SET=(").trim_end_matches(')').split_whitespace().collect();
        assert_eq!(set, NAMES);
    }
}
