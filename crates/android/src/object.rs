//! Objects as toka lays them (toka/src/dex/abi.rs, dex/classes.rs): a class-id word, then a library class's opaque area of `AREA_WORDS` words, which each class of this library lays out for itself, then an app subclass's fields.
//! The library makes a few objects itself (a canvas, a motion event, the cap constants, the exceptions it throws), with the class ids the app table gives (`set_ids`), so each carries the id the app's code expects.
//! They live in the library's own heap, leaked: nothing is collected yet (the collector, docs/APK.md, is a later stage), and the pad makes them once.

use crate::abi;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering};

/// An object's words: its class id, then its opaque area.
pub const WORDS: usize = 1 + abi::AREA_WORDS;

/// Each `abi::LIBRARY_CLASSES` entry's class id in this image (0 until the host reads the app table, and in the host tests).
static IDS: [AtomicU32; abi::LIBRARY_CLASSES.len()] = [const { AtomicU32::new(0) }; abi::LIBRARY_CLASSES.len()];

/// Keep the image's class ids of the library classes (the app table's `APP_LIBRARY_IDS`, in `LIBRARY_CLASSES`' order).
pub fn set_ids(ids: [u32; abi::LIBRARY_CLASSES.len()]) {
    for (cell, id) in IDS.iter().zip(ids) {
        cell.store(id, Ordering::Relaxed);
    }
}

/// The image's class id of `LIBRARY_CLASSES[which]`.
pub fn id(which: usize) -> u32 {
    IDS[which].load(Ordering::Relaxed)
}

/// Word `k` of an object's opaque area.
///
/// # Safety
/// `obj` is an object of a library class (or an app subclass of one), as toka makes them.
pub unsafe fn word(obj: i64, k: usize) -> i64 {
    unsafe { (obj as *const i64).add(1 + k).read() }
}

/// Set word `k` of an object's opaque area.
///
/// # Safety
/// As `word`.
pub unsafe fn set_word(obj: i64, k: usize, v: i64) {
    unsafe { (obj as *mut i64).add(1 + k).write(v) }
}

/// An object's class id.
///
/// # Safety
/// `obj` is an object toka or this library made.
pub unsafe fn class_of(obj: i64) -> u32 {
    unsafe { (obj as *const u64).read() as u32 }
}

/// A new object of class `class`, its area zeroed, kept for good (no collector yet).
pub fn new(class: u32) -> i64 {
    let mut o = Box::new([0i64; WORDS]);
    o[0] = i64::from(class);
    Box::leak(o).as_mut_ptr() as i64
}

/// A new exception of a well-known class (abi.rs `NULL_POINTER`, `INDEX_OUT_OF_BOUNDS`), as the thrown word.
pub fn throw(class: u32) -> i64 {
    new(class)
}
