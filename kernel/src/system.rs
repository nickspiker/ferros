//! The system's programs bound to the kernel (docs/FLASHER.md "The programs ride with the kernel"; ferros_kist::system, where the shape and its checks are host-tested): which capsule a system name starts from this boot, chosen once at boot, and the drop of what an update left unreferenced.
//!
//! - **The choice** (`boot`, main.rs before the slot's mark is decided: a boot on its own set proves itself first, proving.rs): the set bound to the slot this boot came from, when it names this kernel's commit; else the plain names, as every device was installed. Kept for the boot (`CHOSEN`): an update that binds a new set to the other slot changes nothing this boot reads, so the running system keeps its own set until the restart.
//! - **The reads** (`get`, `pieces_len`, `read_pieces`, and `holds` for the install door's rule): a name the chosen set names is read from its object, by the BLAKE3 the set gives (kvault `object_get`); every other name (a development process, the seals list, a device with no set) by its plain name, as before. Never a fallback from the set to a plain name: a set's program that is not in the vault is said and not started.
//! - **Board values** (docs/FLASHER.md "Board values", 2026-12-09): a set also names the release's board values (a driver's inputs under `cam.`), kept as objects beside the capsules. A process's read of a name the chosen set names (`value_bound`) is answered from that object (`get`, thru process.rs `store_route` and service.rs `store_scoped_held`), never from the plain name, and a write or a remove of such a name is refused: the bytes are the release's while that set runs. A boot on the plain names, or on a set from before values, reads the plain names as before.
//! - **The drop** (`drop_after_update`, once the slot an update wrote is marked successful: at the boot that finds it marked with the record still there, main.rs, or the moment it has proven itself and is marked, proving.rs): the other slot's set, every object no remaining set names, and the plain names the running set replaces, each removed and read back gone.

use crate::kvault::KvError;
use crate::vault_boot::ShimStore;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};
use ferros_kist::system::{self as sys, Choice, Set, OBJECTS};

/// The set this boot starts its programs from (`boot`), null for the plain names. Written once at boot, before any process runs, and never again: a leaked box, read lock-free by every core after.
static CHOSEN: AtomicPtr<Set> = AtomicPtr::new(core::ptr::null_mut());

/// The set this boot runs, None for the plain names.
pub fn chosen() -> Option<&'static Set> {
    // SAFETY: written once (`boot`) with a leaked box that is never freed or written again.
    unsafe { CHOSEN.load(Ordering::Acquire).as_ref() }
}

/// What this boot found it lacks (`boot`; ferros_kist::system `lacking`): written once at boot as `CHOSEN` is, null before it.
static LACKING: AtomicPtr<Vec<sys::Lack>> = AtomicPtr::new(core::ptr::null_mut());

/// What this boot lacks of what it should hold, as found at boot: empty on a whole device, and before `boot`.
pub fn lacking() -> &'static [sys::Lack] {
    // SAFETY: written once (`boot`) with a leaked box that is never freed or written again.
    unsafe { LACKING.load(Ordering::Acquire).as_ref() }.map_or(&[], |v| v.as_slice())
}

/// The names a heal has brought since boot (update.rs `heal`): only under the kernel lock, as the update's stage is.
static mut HEALED: Vec<String> = Vec::new();

/// What the device still lacks: `lacking` without what a heal has brought since. Under the kernel lock.
pub fn lacks_now() -> Vec<sys::Lack> {
    // SAFETY: only under the kernel lock, one core at a time.
    let healed = unsafe { &*&raw const HEALED };
    lacking().iter().filter(|l| !healed.contains(&l.name)).cloned().collect()
}

/// A heal brought `name`. Under the kernel lock.
pub fn healed(name: &str) {
    // SAFETY: only under the kernel lock, one core at a time.
    unsafe { (*&raw mut HEALED).push(String::from(name)) };
}

/// `boot`'s last step: what the boot lacks kept for `lacking`, and said when there is any.
fn lacks(l: Vec<sys::Lack>) {
    if !l.is_empty() {
        crate::flashlog::line(&alloc::format!("system: this device lacks A#{} of what it should hold: {} (the stower fetches what a release names for this kernel: docs/FLASHER.md \"A fresh device comes up whole\")", l.len(), l.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(" ")));
    }
    LACKING.store(Box::leak(Box::new(l)), Ordering::Release);
}

/// The running set's id (ferros_kist::system `set_id`), zeros for the plain names: the door's Read [15], the update's "nothing to update".
pub fn running_id() -> [u8; 32] {
    chosen().map_or([0; 32], |s| s.id())
}

/// Whether `name` (a full vault name) is a board value the chosen set names: read from the set's object, and not written, while this boot runs.
pub fn value_bound(name: &str) -> bool {
    chosen().is_some_and(|c| c.names_value(name))
}

/// The value a capsule is started from, or a driver's board value is read from: the chosen set's object for a name it names, else the plain name. Under the vault's lock.
pub fn get(s: &mut ShimStore, name: &str) -> Result<Option<Vec<u8>>, KvError> {
    match chosen().and_then(|c| c.blake3_of(name)) {
        Some(h) => s.object_get(OBJECTS, &h).inspect(|v| missing(name, v.is_none())),
        None => s.get_by_key(name),
    }
}

/// `get`'s length for a value kept in pieces (an object always is). Under the vault's lock.
pub fn pieces_len(s: &mut ShimStore, name: &str) -> Result<Option<usize>, KvError> {
    match chosen().and_then(|c| c.blake3_of(name)) {
        Some(h) => s.object_len(OBJECTS, &h).inspect(|v| missing(name, v.is_none())),
        None => s.pieces_len(name),
    }
}

/// `get` a piece at a time (kvault `read_pieces`). Under the vault's lock.
pub fn read_pieces(s: &mut ShimStore, name: &str, sink: impl FnMut(usize, &[u8])) -> Result<Option<usize>, KvError> {
    match chosen().and_then(|c| c.blake3_of(name)) {
        Some(h) => s.object_read(OBJECTS, &h, sink),
        None => s.read_pieces(name, sink),
    }
}

/// Whether the device holds a program by this name: the chosen set names it, or a plain name holds it (the install door's rule: shut once `init` is there). Under the vault's lock.
pub fn holds(s: &mut ShimStore, name: &str) -> bool {
    chosen().is_some_and(|c| c.blake3_of(name).is_some()) || s.keys().ok().is_some_and(|k| k.iter().any(|n| n == name))
}

fn missing(name: &str, gone: bool) {
    if gone {
        crate::flashlog::line(&alloc::format!("system: the running set names {name}, and its capsule is not in the vault; not started (no plain name stands in for it)"));
    }
}

/// The programs the device runs and so needs from any update (ferros_kist::system `missing`): the chosen set's names, else the plain names of `NAMES` it holds. Under the vault's lock.
pub fn needs(s: &mut ShimStore) -> Vec<String> {
    match chosen() {
        Some(c) => c.capsules.iter().map(|c| c.name.clone()).collect(),
        None => {
            let keys = s.keys().unwrap_or_default();
            sys::NAMES.iter().filter(|n| keys.iter().any(|k| k == *n)).map(|n| String::from(*n)).collect()
        }
    }
}

/// A slot's set as the vault keeps it: None when there is none, Some(Err) when one does not read.
pub fn bound(s: &mut ShimStore, slot: u8) -> Option<Result<Set, &'static str>> {
    let key = sys::slot_key(slot)?;
    match s.get_by_key(key) {
        Ok(Some(doc)) => Some(Set::read(&doc)),
        Ok(None) => None,
        Err(_) => Some(Err("the slot's set could not be read")),
    }
}

/// The set bound to `slot`, written and read back the same: what an update writes before it switches to the slot (update.rs).
pub fn bind(s: &mut ShimStore, set: &Set) -> Result<(), &'static str> {
    let key = sys::slot_key(set.slot).ok_or("no such slot")?;
    let doc = set.document(crate::settings::eagle_now()).ok_or("the set's document did not build")?;
    s.set(key, &doc).map_err(|_| "the vault did not keep the set")?;
    match s.get_by_key(key) {
        Ok(Some(back)) if back == doc => Ok(()),
        _ => Err("the set did not read back as written"),
    }
}

/// At a cold boot, before the slot's mark is decided (main.rs): the choice made and said. True when this boot starts the set bound to its slot, the programs released with this kernel.
/// Nothing is dropped here: the old set and the plain names stay whole until the slot is marked successful (`drop_after_update`), so a fallback finds them.
pub fn boot(s: &mut ShimStore) -> bool {
    let booted = crate::slot::booted();
    let set = booted.and_then(|b| bound(s, b));
    match sys::choose(set.as_ref(), booted, &crate::update::COMMIT) {
        Choice::Set => {
            let Some(Ok(set)) = set else { return false };
            let gone = sys::lacking(Some(&set), &[], |c| matches!(s.object_len(OBJECTS, &c.blake3), Ok(Some(n)) if n as u64 == c.size));
            crate::flashlog::line(&alloc::format!(
                "system: this boot starts the programs of release {} bound to slot {} ({}, A#{} board values, its set G#{:02X}{:02X}{:02X}{:02X}){}",
                ferros_kist::update::commit_words(&set.release),
                if set.slot == 0 { 'a' } else { 'b' },
                sys::programs_words(set.capsules.len() as u64, set.capsules.len() as u64),
                set.values.len(),
                set.id()[0],
                set.id()[1],
                set.id()[2],
                set.id()[3],
                if gone.is_empty() { String::new() } else { alloc::format!("; NOT in the vault: {}", gone.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(" ")) }
            ));
            lacks(gone);
            CHOSEN.store(Box::leak(Box::new(set)), Ordering::Release);
            true
        }
        Choice::Plain(why) => {
            crate::flashlog::line(&alloc::format!("system: this boot starts the programs by their plain names: {why}"));
            lacks(sys::lacking(None, &s.keys().unwrap_or_default(), |_| false));
            false
        }
    }
}

/// The drop, once the slot an update wrote has started and is marked successful (update.rs `boot_check` or `proved` said so): what the running set leaves unreferenced. Nothing when this boot runs the plain names. Under the vault's lock.
pub fn drop_after_update(s: &mut ShimStore) {
    if let Some(set) = chosen() {
        drop_old(s, set);
    }
}

/// The drop after the slot an update wrote started and marked itself successful: the other slot's set, the objects no remaining set names, the plain names the running set replaces. Each removed and read back gone; a removal that fails is said and left for the next update's drop.
fn drop_old(s: &mut ShimStore, running: &Set) {
    let mut said = Vec::new();
    if let Some(key) = sys::slot_key(1 - running.slot) {
        let gone = s.remove_key(key).is_ok() && matches!(s.get_by_key(key), Ok(None));
        said.push(if gone { String::from("the other slot's set") } else { String::from("the other slot's set NOT removed") });
    }
    let objects = s.addrs(OBJECTS).unwrap_or_default();
    let mut dropped = 0u64;
    for a in sys::unreferenced(&objects, &[running]) {
        if s.object_remove(OBJECTS, &a).is_ok() && matches!(s.object_len(OBJECTS, &a), Ok(None)) {
            dropped += 1;
        } else {
            said.push(alloc::format!("an object G#{:02X}{:02X}{:02X}{:02X} NOT removed", a[0], a[1], a[2], a[3]));
        }
    }
    let keys = s.keys().unwrap_or_default();
    let mut plain = 0u64;
    for c in &running.capsules {
        if keys.iter().any(|k| *k == c.name) {
            if s.remove_key(&c.name).is_ok() && matches!(s.get_by_key(&c.name), Ok(None)) {
                plain += 1;
            } else {
                said.push(alloc::format!("the plain {} NOT removed", c.name));
            }
        }
    }
    crate::flashlog::line(&alloc::format!("system: the update started and marked this slot successful: dropped {}, A#{dropped} capsules no set names and A#{plain} plain names the set replaces", said.join(", ")));
}

/// The glass's line while an update stores its programs and writes the slot, when no attest screen draws it (update.rs "The write's progress"): "updating ferros: its programs 12 of 22", the numbers in the device's base.
pub fn programs_note(done: u64, all: u64) -> crate::glass::Note {
    use ferros_glass::{Num, Say};
    let mut n = crate::glass::Note::new();
    n.s("updating ferros: its programs ");
    n.n(Num::Count(done));
    n.s(" of ");
    n.n(Num::Count(all));
    n
}
