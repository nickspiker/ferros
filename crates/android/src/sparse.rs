//! android.util's SparseArray, SparseIntArray, SparseBooleanArray and LongSparseArray (docs/APK.md "Collections"): integer keys in ascending order with their values (a Rust `Vec` its area names, freed with it), found by halving, as Android keeps them; `keyAt`/`valueAt` index that order.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// The pairs, ascending by key.
type Pairs = Vec<(i64, i64)>;
const PAIRS: usize = 0;
unsafe fn pairs<'a>(s: i64) -> &'a mut Pairs {
    let p = unsafe { word(s, PAIRS) } as *mut Pairs;
    if p.is_null() {
        let b = Box::into_raw(Box::new(Pairs::new()));
        unsafe { set_word(s, PAIRS, b as i64) };
        return unsafe { &mut *b };
    }
    unsafe { &mut *p }
}
/// The pairs of an object array (a SparseArray or LongSparseArray), for the collector: their values hold references.
pub unsafe fn values<'a>(s: i64) -> &'a [(i64, i64)] {
    let p = unsafe { word(s, PAIRS) } as *const Pairs;
    if p.is_null() { &[] } else { unsafe { (*p).as_slice() } }
}
/// A sparse array's pairs freed (the collector, when it dies).
pub unsafe fn free(s: i64) {
    let p = unsafe { word(s, PAIRS) } as *mut Pairs;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(s, PAIRS, 0) };
    }
}
/// The key as its class keeps it: an int's 32 bits for the int-keyed arrays (sign-extended), a long's 64 for LongSparseArray.
fn key_of(this: i64, k: i64) -> i64 {
    let long = object::id(abi::LONG_SPARSE_ARRAY);
    if long != 0 && unsafe { object::class_of(this) } == long { k } else { i64::from(k as i32) }
}
/// `<init>()V`, `<init>(I)V` (a size hint).
pub unsafe fn init(this: i64) -> i64 {
    unsafe {
        set_word(this, PAIRS, 0);
        pairs(this);
    }
    0
}
pub unsafe fn init_capacity(this: i64, _n: i64) -> i64 {
    unsafe { init(this) }
}
/// `put(I…)V`, `append(I…)V`: the key's value set (inserted in its order where new).
pub unsafe fn put(this: i64, k: i64, v: i64) -> i64 {
    let k = key_of(this, k);
    let p = unsafe { pairs(this) };
    match p.binary_search_by_key(&k, |e| e.0) {
        Ok(i) => p[i].1 = v,
        Err(i) => p.insert(i, (k, v)),
    }
    0
}
/// `get(I)…` (null, 0 or false for a key it has not), `get(I…)…` (the default given).
pub unsafe fn get_or(this: i64, k: i64, default: i64) -> Ret {
    let k = key_of(this, k);
    let p = unsafe { pairs(this) };
    Ret::of(p.binary_search_by_key(&k, |e| e.0).map_or(default, |i| p[i].1))
}
pub unsafe fn get(this: i64, k: i64) -> Ret {
    unsafe { get_or(this, k, 0) }
}
/// `remove(I)V`, `delete(I)V`, `removeAt(I)V`, `clear()V`, `size()I`, `keyAt(I)…`, `valueAt(I)…`, `indexOfKey(I)I` (the complement of the insertion point where absent, as Android's binary search answers).
pub unsafe fn remove(this: i64, k: i64) -> i64 {
    let k = key_of(this, k);
    let p = unsafe { pairs(this) };
    if let Ok(i) = p.binary_search_by_key(&k, |e| e.0) {
        p.remove(i);
    }
    0
}
/// WHY the tests: the index is the app's; Android throws ArrayIndexOutOfBoundsException for one outside the array.
fn bad_index() -> Ret {
    Ret::throw(object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0))
}
pub unsafe fn remove_at(this: i64, i: i64) -> i64 {
    let p = unsafe { pairs(this) };
    if i < 0 || i as usize >= p.len() {
        return bad_index().thrown;
    }
    p.remove(i as usize);
    0
}
pub unsafe fn clear(this: i64) -> i64 {
    unsafe { pairs(this) }.clear();
    0
}
pub unsafe fn size(this: i64) -> Ret {
    Ret::of(unsafe { pairs(this) }.len() as i64)
}
pub unsafe fn key_at(this: i64, i: i64) -> Ret {
    let p = unsafe { pairs(this) };
    if i < 0 || i as usize >= p.len() {
        return bad_index();
    }
    Ret::of(p[i as usize].0)
}
pub unsafe fn value_at(this: i64, i: i64) -> Ret {
    let p = unsafe { pairs(this) };
    if i < 0 || i as usize >= p.len() {
        return bad_index();
    }
    Ret::of(p[i as usize].1)
}
pub unsafe fn index_of_key(this: i64, k: i64) -> Ret {
    let k = key_of(this, k);
    Ret::of(match unsafe { pairs(this) }.binary_search_by_key(&k, |e| e.0) {
        Ok(i) => i as i64,
        Err(i) => !(i as i64),
    })
}
/// `clone()…`: a new array of the same class with the same pairs.
pub unsafe fn clone(this: i64) -> Ret {
    let c = object::new(unsafe { object::class_of(this) });
    unsafe {
        set_word(c, PAIRS, Box::into_raw(Box::new(pairs(this).clone())) as i64);
    }
    Ret::of(c)
}
/// `SparseArray.contentEquals(…)Z` (the same keys, values by `equals`), `contentHashCode()I` (Android's: 31 times the hash so far plus each key and its value's hash).
pub unsafe fn content_equals(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::of(0);
    }
    let (a, b) = unsafe { (pairs(this).clone(), pairs(other).clone()) };
    if a.len() != b.len() {
        return Ret::of(0);
    }
    for ((ka, va), (kb, vb)) in a.into_iter().zip(b) {
        if ka != kb {
            return Ret::of(0);
        }
        let same = if va == 0 { vb == 0 } else {
            let r = unsafe { crate::jlang::object_equals_dispatch(va, vb) };
            if r.thrown != 0 {
                return r;
            }
            r.value != 0
        };
        if !same {
            return Ret::of(0);
        }
    }
    Ret::of(1)
}
pub unsafe fn content_hash_code(this: i64) -> Ret {
    let mut h: i32 = 0;
    for (k, v) in unsafe { pairs(this) }.clone() {
        let vh = if v == 0 { 0 } else {
            let r = unsafe { crate::jlang::object_hash_dispatch(v) };
            if r.thrown != 0 {
                return r;
            }
            r.value as i32
        };
        // Java's int arithmetic wraps: the hash is defined modulo 2^32.
        h = h.wrapping_mul(31).wrapping_add(k as i32).wrapping_mul(31).wrapping_add(vh);
    }
    Ret::of(i64::from(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keys kept ascending whatever the order they come in, indexed by place, a missing key's default.
    #[test]
    fn sparse_arrays_keep_order() {
        unsafe {
            let s = object::new(0);
            init(s);
            put(s, 30, 3);
            put(s, 10, 1);
            put(s, 20, 2);
            put(s, 10, 11);
            assert_eq!(size(s).value, 3);
            assert_eq!((key_at(s, 0).value, value_at(s, 0).value), (10, 11));
            assert_eq!(get_or(s, 99, 7).value, 7);
            assert_eq!(index_of_key(s, 20).value, 1);
            assert!(index_of_key(s, 25).value < 0);
            remove(s, 20);
            assert_eq!(key_at(s, 1).value, 30);
            assert!(key_at(s, 5).thrown != 0);
        }
    }
}
