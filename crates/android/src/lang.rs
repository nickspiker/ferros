//! java.lang and java.util: `Object`'s constructor and `ArrayList` over a Rust `Vec`.
//! An ArrayList's opaque word 0 holds a pointer to its `Vec<i64>` (each element a reference), made by its constructor and leaked: nothing frees it until the collector comes (docs/APK.md), and the pad makes one.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// `ArrayList`'s area: word 0 its elements.
const LIST: usize = 0;

/// `java.lang.Object.<init>()V`: nothing to set up.
pub fn object_init(_this: i64) -> i64 {
    0
}

/// The list's elements.
///
/// # Safety
/// `this` is an ArrayList whose constructor ran (Java runs a constructor before any other member).
unsafe fn list<'a>(this: i64) -> &'a mut Vec<i64> {
    unsafe { &mut *(word(this, LIST) as *mut Vec<i64>) }
}

/// `java.util.ArrayList.<init>()V`: an empty list.
///
/// # Safety
/// `this` is a new ArrayList object.
pub unsafe fn array_list_init(this: i64) -> i64 {
    let v: Box<Vec<i64>> = Box::new(Vec::new());
    unsafe { set_word(this, LIST, Box::into_raw(v) as i64) };
    0
}

/// `java.util.ArrayList.add(Ljava/lang/Object;)Z`: appended; always true, as Java's says.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_add(this: i64, element: i64) -> Ret {
    unsafe { list(this) }.push(element);
    Ret::of(1)
}

/// `java.util.ArrayList.get(I)Ljava/lang/Object;`: the element at `index`, or an IndexOutOfBoundsException.
/// WHY the bounds check: the index is the app's value, and Java's semantics demand the exception for one outside the list; unchecked, the read would land past the Vec's buffer.
/// PROOF it is needed: PadView.onDraw indexes the list by a loop counter it bounds by `size()` itself, but nothing stops any app's code from passing any int.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_get(this: i64, index: i64) -> Ret {
    let v = unsafe { list(this) };
    // A negative int, as an i64, becomes a huge usize: one test covers both ends.
    match v.get(index as usize) {
        Some(&e) => Ret::of(e),
        None => Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS)),
    }
}

/// `java.util.ArrayList.size()I`.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_size(this: i64) -> Ret {
    Ret::of(unsafe { list(this) }.len() as i64)
}

/// `java.util.ArrayList.clear()V`.
///
/// # Safety
/// As `list`.
pub unsafe fn array_list_clear(this: i64) -> i64 {
    unsafe { list(this) }.clear();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_holds_what_was_added() {
        let l = object::new(0);
        unsafe {
            assert_eq!(array_list_init(l), 0);
            assert_eq!(array_list_size(l), Ret::of(0));
            assert_eq!(array_list_add(l, 77), Ret::of(1));
            assert_eq!(array_list_add(l, 99), Ret::of(1));
            assert_eq!(array_list_size(l), Ret::of(2));
            assert_eq!(array_list_get(l, 0), Ret::of(77));
            assert_eq!(array_list_get(l, 1), Ret::of(99));
            assert_eq!(array_list_clear(l), 0);
            assert_eq!(array_list_size(l), Ret::of(0));
        }
    }

    #[test]
    fn an_index_outside_the_list_throws() {
        let l = object::new(0);
        unsafe {
            array_list_init(l);
            array_list_add(l, 5);
            for bad in [1i64, -1, i64::from(i32::MAX), i64::from(i32::MIN)] {
                let r = array_list_get(l, bad);
                assert_eq!(r.value, 0);
                assert_ne!(r.thrown, 0);
                assert_eq!(object::class_of(r.thrown), abi::INDEX_OUT_OF_BOUNDS);
            }
        }
    }
}
