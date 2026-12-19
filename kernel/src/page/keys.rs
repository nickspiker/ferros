//! The page's keys: what the kernel's logic files ask of keys.rs, answered in plain memory.
//! The device holds the ira and the wairua in CPU registers and opens them only in code lifted to assembly (keys.rs, kernel/keyreg); a page has no such registers, and a demo holds no real identity (owner, 2026-12-18: "the rules are for production builds. As long as it works and looks good, it doesn't have to be secure like literally at all").
//! Each function gives the value its device namesake documents (the same BLAKE3 derivations, by the blake3 crate), so everything above derives, seals and addresses as it does on a device.

use core::sync::atomic::{AtomicU32, Ordering};

pub const IRA: u32 = 0;
pub const WAIRUA: u32 = 1;

/// The two secrets, in the clear, and which are set (bit 0 the ira, bit 1 the wairua).
static mut SECRET: [[u8; 32]; 2] = [[0; 32]; 2];
static PRESENT: AtomicU32 = AtomicU32::new(0);

/// A key the kernel keeps. On the device it is sealed under the wairua; here it is the key itself.
#[derive(Clone, Copy)]
pub struct Held {
    key: [u8; 32],
}

/// Overwrite, in a way the compiler keeps.
pub fn wipe(b: &mut [u8]) {
    for x in b.iter_mut() {
        unsafe { core::ptr::write_volatile(x, 0) };
    }
}

pub(crate) fn wipe_value<T>(v: &mut T) {
    let p = v as *mut T as *mut u8;
    for k in 0..core::mem::size_of::<T>() {
        unsafe { core::ptr::write_volatile(p.add(k), 0) };
    }
}

/// One memory with no cache of the kernel's: the wipe is the whole of it.
pub fn wipe_to_dram(b: &mut [u8]) {
    wipe(b);
}

pub(crate) fn wipe_value_to_dram<T>(v: &mut T) {
    wipe_value(v);
}

fn secret(slot: u32) -> Option<[u8; 32]> {
    (PRESENT.load(Ordering::Acquire) & (1 << slot) != 0).then(|| unsafe { core::ptr::read(&raw const SECRET[slot as usize]) })
}

/// Hold `value` as this boot's ira (slot 0) or wairua (slot 1); `value` is wiped.
pub fn set(slot: u32, value: &mut [u8; 32]) -> bool {
    unsafe { core::ptr::write(&raw mut SECRET[slot as usize], *value) };
    wipe(value);
    PRESENT.fetch_or(1 << slot, Ordering::AcqRel);
    true
}

/// `blake3::derive_key(context, secret)` for the secret in `slot`; None if it is not held.
pub fn derive(slot: u32, context: &str) -> Option<[u8; 32]> {
    Some(blake3::derive_key(context, &secret(slot)?))
}

/// `blake3::Hasher::new_keyed(&derive_key(context, wairua))` over `msg`, its XOF into `out`. False if the wairua is not held.
pub fn stream(context: &str, msg: &[u8], out: &mut [u8]) -> bool {
    let Some(w) = secret(WAIRUA) else {
        return false;
    };
    let mut h = blake3::Hasher::new_keyed(&blake3::derive_key(context, &w));
    h.update(msg);
    h.finalize_xof().fill(out);
    true
}

/// Hold a key that arrived in memory; `plain` is wiped. None without the wairua, as on the device.
pub fn hold(plain: &mut [u8; 32]) -> Option<Held> {
    let h = secret(WAIRUA).map(|_| Held { key: *plain });
    wipe(plain);
    h
}

pub fn held_open(h: &Held) -> Option<[u8; 32]> {
    secret(WAIRUA).map(|_| h.key)
}

/// `blake3::derive_key(context, key ‖ msg)` for a held key.
pub fn held_derive(h: &Held, context: &str, msg: &[u8]) -> Option<[u8; 32]> {
    secret(WAIRUA)?;
    let mut hs = blake3::Hasher::new_derive_key(context);
    hs.update(&h.key);
    hs.update(msg);
    Some(*hs.finalize().as_bytes())
}

/// `held_derive` whose result is held in turn.
pub fn held_rederive(h: &Held, context: &str, msg: &[u8]) -> Option<Held> {
    held_derive(h, context, msg).map(|key| Held { key })
}

/// `blake3::keyed_hash(key, msg)` for a held key.
pub fn held_keyed(h: &Held, msg: &[u8]) -> Option<[u8; 32]> {
    secret(WAIRUA)?;
    Some(*blake3::keyed_hash(&h.key, msg).as_bytes())
}

/// The identity's root at unlock, held: `keyed_hash(derive_key(id_context, ira), device_secret ‖ seed)`. None without the ira or the wairua.
pub fn id_root(id_context: &str, device_secret: &[u8; 32], seed: &[u8; 32]) -> Option<Held> {
    secret(WAIRUA)?;
    let k = blake3::derive_key(id_context, &secret(IRA)?);
    let mut m = [0u8; 64];
    m[..32].copy_from_slice(device_secret);
    m[32..].copy_from_slice(seed);
    Some(Held { key: *blake3::keyed_hash(&k, &m).as_bytes() })
}

/// The cores' share of the secrets (keys.rs `serve`): on a page they are in the one memory every worker reads, so there is nothing to hand over and nothing to forget.
pub fn serve() {}

pub fn forget_missing() {}
