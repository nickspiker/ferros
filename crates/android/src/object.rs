//! Objects as toka lays them (toka/src/dex/abi.rs, dex/classes.rs): a class-id word, then a library class's opaque area of `AREA_WORDS` words, which each class of this library lays out for itself, then an app subclass's fields.
//! The library makes a few objects itself (a canvas, a motion event, the exceptions it throws), with the class ids the app table gives (`set_ids`), so each carries the id the app's code expects; the cap constants are statics of the library, outside the Java heap.
//! They live in the Java heap (gc.rs), allocated without collecting (a library member's arguments are in its caller's frame, but the library's own locals are in none), so the host roots the ones it keeps; in the host tests, where there is no app, each is a leaked box.

use crate::abi;
#[cfg(test)]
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

/// A new object of class `class`, its area zeroed: a class the app names not (id 0) is made as java.lang.Object's, so no object of the heap has the header a free slot has.
pub fn new(class: u32) -> i64 {
    let class = if class == 0 { abi::OBJECT } else { class };
    #[cfg(not(test))]
    {
        let p = crate::gc::global().alloc(8 * WORDS, true);
        unsafe { (p as *mut u64).write(u64::from(class)) };
        p as i64
    }
    #[cfg(test)]
    {
        let mut o = Box::new([0i64; WORDS]);
        o[0] = i64::from(class);
        Box::leak(o).as_mut_ptr() as i64
    }
}

/// A new object of class `class` from the collector, which may collect first: for a library member that makes an object its caller keeps (`Bitmap.createBitmap`), whose own arguments are in its caller's frame and which holds no other object of the heap across the call.
pub fn new_collected(class: u32) -> i64 {
    let class = if class == 0 { abi::OBJECT } else { class };
    #[cfg(not(test))]
    {
        let p = crate::gc::global().alloc(8 * WORDS, false);
        unsafe { (p as *mut u64).write(u64::from(class)) };
        p as i64
    }
    #[cfg(test)]
    {
        new(class)
    }
}

/// A new exception of a well-known class (abi.rs `NULL_POINTER`, `INDEX_OUT_OF_BOUNDS`), as the thrown word.
pub fn throw(class: u32) -> i64 {
    new(class)
}
