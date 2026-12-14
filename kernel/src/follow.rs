//! The device settings that follow the person (docs/SETTINGS.md "What follows the person"; owner, 2026-12-11: a person's choice belongs to the identity and follows them to every device; ahau_core::follow is the table).
//!
//! - **Three things a setting**: its value on this device (where it always was: a preference's byte, a sound knob's word, a guard's bit), the identity's value as its service last wrote it (payloads/fgtw, from the person's space: settings flow identity to device only), and whether the device follows the identity's (the default) or keeps its own.
//! - **The rule.** The identity's value is put into effect when it arrives differing from the one last written here, on a device that follows, and when a device is told to follow again. A choice made on the device (a settings page, a pinch in a kist, the attest screen, a key) is the value from then on, until the identity's next changes. So a fresh device, which has no value of the identity's kept, takes every one at its first join, and a device back from a reset the same.
//! - **Why not the base's rule** (base.rs: the identity's rules while the device follows, whatever is set here): the base has one writer, its settings page, which asks the identity service instead while the device follows. These have writers that cannot (the app scale is pinched inside any kist and on the attest screen before anyone is present, the alarm's level moves under the volume keys, a slider is live under a finger), and a person offline must still be able to change them.
//! - **A guard is tightened only**: the identity's on turns it on here; its off turns nothing off, since off is an approve on this device's own attest screen (docs/AUTH.md "Require attest").
//! - **Kept** in the device settings document (settings.rs) as `<name>_identity` (absent, none yet) and `<name>_follow` (absent, 1), and the kists' sound as `kist_sound_identity` and `kist_sound_follow`.
//! - **Nothing here is read up**: no call hands a value of this device's to the identity service.
//!
//! Everything is touched under the kernel lock (a syscall, or `with_lock`).

use ahau_core::follow::{Store, ALL, COUNT, KIST_SOUND};
use alloc::vec::Vec;
use core::sync::atomic::Ordering::Relaxed;

use crate::settings::SoundNode;

/// The identity having no value for a setting.
const NONE: u64 = u64::MAX;

struct State {
    /// The identity's value for each setting as its service last wrote it, `NONE` for none.
    identity: [u64; COUNT],
    /// The settings this device keeps its own for, a bit each by its number.
    own: u32,
    /// Whether this device keeps its own kists' sound.
    kist_own: bool,
}

static mut STATE: State = State { identity: [NONE; COUNT], own: 0, kist_own: false };
/// The identity's kists' sound as its service last wrote it: as many as the person has set, a list, no table.
static mut KIST_IDENTITY: Vec<SoundNode> = Vec::new();

// The table's preferences and knobs are the kernel's own (process.rs): one that moved would follow the wrong byte.
const _: () = {
    use crate::process as p;
    let prefs = [p::PREF_LAYOUT, p::PREF_WHITE, p::PREF_THEME, p::PREF_SCALE, p::PREF_DITHER, p::PREF_SCOPE, p::PREF_SOUND, p::PREF_HELM, p::PREF_PROX_WAKE, p::PREF_TORCH_LEVEL, p::PREF_TORCH_STROBE, p::PREF_TORCH_DUTY, p::PREF_TORCH_TIMEOUT];
    let mut i = 0;
    while i < prefs.len() {
        assert!(matches!(ALL[i].store, Store::Pref(x) if x as usize == prefs[i]));
        i += 1;
    }
    while i < ahau_core::follow::GUARD as usize {
        assert!(matches!(ALL[i].store, Store::Knob(l, k) if l as usize == p::CONTROL_SOUND && k as usize == p::CONTROL_SOUND_DOWN + i - prefs.len()));
        i += 1;
    }
    // The alerts' follow of the music: the sound's knob 9 (settings.rs `KNOBS`, `sound_follow`).
    assert!(matches!(ALL[ahau_core::follow::SOUND_ALERT_MUSIC as usize].store, Store::Knob(l, 9) if l as usize == p::CONTROL_SOUND));
    // How coarse a puck's place is: preference 10.
    assert!(matches!(ALL[ahau_core::follow::PLACE as usize].store, Store::Pref(x) if x as usize == p::PREF_PLACE));
    assert!(COUNT <= 32);
};

fn state() -> &'static mut State {
    unsafe { &mut *(&raw mut STATE) }
}

fn kist_identity() -> &'static mut Vec<SoundNode> {
    unsafe { &mut *(&raw mut KIST_IDENTITY) }
}

/// The identity's value for setting `i` as last written, and whether this device keeps its own (settings.rs writes them).
pub fn identity(i: usize) -> Option<u64> {
    Some(state().identity[i]).filter(|&v| v != NONE)
}
pub fn own(i: usize) -> bool {
    state().own >> i & 1 == 1
}
pub fn kist_own() -> bool {
    state().kist_own
}
pub fn kist_nodes() -> &'static [SoundNode] {
    kist_identity()
}

/// Whether `value` is one setting `i` can hold: the table's range, and for a preference the kernel's own.
fn valid(i: usize, value: u64) -> bool {
    ahau_core::follow::ok(i as u8, value)
        && match ALL[i].store {
            Store::Pref(index) => crate::process::pref_ok(index as usize, value as u8),
            _ => true,
        }
}

/// Setting `i`'s value on this device now, as it is kept (a knob never set is all ones).
fn now(i: usize) -> u64 {
    match ALL[i].store {
        Store::Pref(index) => crate::process::pref(index as usize) as u64,
        Store::Knob(link, slot) => crate::process::CONTROL[link as usize][slot as usize].load(Relaxed),
        Store::Guard(g) => crate::settings::GUARDS.load(Relaxed) >> g & 1,
    }
}

/// Setting `i` put to `value` exactly (a keep refused puts back what was).
fn put(i: usize, value: u64) {
    match ALL[i].store {
        Store::Pref(index) => crate::process::set_pref_held(index as usize, value as u8),
        Store::Knob(link, slot) => crate::process::knob_set_held(link as usize, slot as usize, value),
        Store::Guard(g) => {
            if value == 1 {
                crate::settings::GUARDS.fetch_or(1 << g, Relaxed);
            } else {
                crate::settings::GUARDS.fetch_and(!(1 << g), Relaxed);
            }
        }
    }
}

/// Loaded from the settings document at boot, or a document stored from the bridge (settings.rs `apply`): what the identity last wrote and the switch, nothing put into effect (the values are the document's own fields).
/// WHY `valid`: the document can be stored from the bridge; a value outside its setting's range is read as none.
pub fn load(i: usize, identity: Option<u64>, own: bool) {
    let s = state();
    s.identity[i] = identity.filter(|&v| valid(i, v)).unwrap_or(NONE);
    s.own = s.own & !(1 << i) | (own as u32) << i;
}

/// The kists' sound as the document keeps the identity's, and the switch.
pub fn load_kists(nodes: Vec<SoundNode>, own: bool) {
    *kist_identity() = nodes;
    state().kist_own = own;
}

/// The identity's value for setting `i`, from its service (SYS_FOLLOW op 0): kept, and put into effect when it differs from the one last written and the device follows. None: the identity has none, and nothing changes here but that.
/// False for a value outside the setting's range, and when the vault refuses the document (everything then as it was).
pub fn set_identity(i: usize, value: Option<u64>, keep: impl FnOnce() -> bool) -> bool {
    if value.is_some_and(|v| !valid(i, v)) {
        return false;
    }
    let new = value.unwrap_or(NONE);
    let was = state().identity[i];
    if was == new {
        return true;
    }
    let before = now(i);
    state().identity[i] = new;
    // The rule (ahau_core::follow `arrives`, host-tested): what, if anything, is put into effect.
    let applied = ahau_core::follow::arrives(i as u8, Some(was).filter(|&v| v != NONE), value, own(i));
    if let Some(v) = applied {
        put(i, v);
    }
    if keep() {
        true
    } else {
        state().identity[i] = was;
        if applied.is_some() {
            put(i, before);
        }
        false
    }
}

/// Whether this device keeps its own for setting `i`, or for the kists' sound (`KIST_SOUND`), from a settings page (SYS_FOLLOW op 1). Told to follow again, the identity's value is put into effect at once.
pub fn set_own(i: usize, keeps: bool, keep: impl FnOnce() -> bool) -> bool {
    if i == KIST_SOUND as usize {
        let was = state().kist_own;
        let before: Vec<SoundNode> = unsafe { (*(&raw const crate::settings::SOUND_NODES)).clone() };
        state().kist_own = keeps;
        if was && !keeps {
            for n in kist_identity().iter() {
                node_put(n);
            }
        }
        if keep() {
            return true;
        }
        state().kist_own = was;
        unsafe { *(&raw mut crate::settings::SOUND_NODES) = before };
        return false;
    }
    let was = own(i);
    let before = now(i);
    let s = state();
    s.own = s.own & !(1 << i) | (keeps as u32) << i;
    // Told to follow again: the identity's value as a fresh device would take it (`arrives` with nothing kept).
    let applied = if was && !keeps { ahau_core::follow::arrives(i as u8, None, identity(i), false) } else { None };
    if let Some(v) = applied {
        put(i, v);
    }
    if keep() {
        true
    } else {
        let s = state();
        s.own = s.own & !(1 << i) | (was as u32) << i;
        if applied.is_some() {
            put(i, before);
        }
        false
    }
}

/// A kist's node of the sound's level tree set to the identity's, added when the kist has not played here yet (it then plays at the person's level from its first stream).
fn node_put(n: &SoundNode) {
    let nodes = unsafe { &mut *(&raw mut crate::settings::SOUND_NODES) };
    match nodes.iter_mut().find(|x| x.thing == n.thing) {
        Some(x) => (x.down, x.muted) = (n.down, n.muted),
        None => nodes.push(*n),
    }
}

/// The identity's level and mute for one kist, from its service (SYS_FOLLOW op 3): kept, and put into effect when it differs from the one last written and the device follows.
/// The audio service reads a kist's node at its next stream's start; a stream playing now keeps the level it started with.
pub fn set_kist_identity(node: SoundNode, keep: impl FnOnce() -> bool) -> bool {
    let list = kist_identity();
    let at = list.iter().position(|x| x.thing == node.thing);
    if at.is_some_and(|i| list[i].down == node.down && list[i].muted == node.muted) {
        return true;
    }
    let was = at.map(|i| list[i]);
    let before: Vec<SoundNode> = unsafe { (*(&raw const crate::settings::SOUND_NODES)).clone() };
    match at {
        Some(i) => list[i] = node,
        None => list.push(node),
    }
    if !kist_own() {
        node_put(&node);
    }
    if keep() {
        return true;
    }
    match (at, was) {
        (Some(i), Some(w)) => list[i] = w,
        _ => {
            list.pop();
        }
    }
    unsafe { *(&raw mut crate::settings::SOUND_NODES) = before };
    false
}

/// SYS_FOLLOW op 2's answer for setting `i` or the kists' sound: bit 0 the device keeps its own, bit 1 the identity has a value, bits 8 to 39 that value.
pub fn word(i: usize) -> u64 {
    if i == KIST_SOUND as usize {
        return kist_own() as u64 | (!kist_identity().is_empty() as u64) << 1;
    }
    match identity(i) {
        Some(v) => own(i) as u64 | 2 | (v & 0xFFFF_FFFF) << 8,
        None => own(i) as u64,
    }
}
