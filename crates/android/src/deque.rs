//! java.util's ArrayDeque, LinkedList and PriorityQueue (docs/APK.md "Collections"): each kept as the library's list (lang.rs, a `Vec` its area names), the first element its head; a PriorityQueue's elements kept in its order (each insert placed by halving, its comparator's or the natural one's), so its head is always its least, and its iteration, which Java leaves unspecified, is that order.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, collections, lang};

/// A PriorityQueue's area: word 0 its list (lang.rs), word 1 its comparator (null for the natural order).
const COMPARATOR: usize = 1;
/// The words of a PriorityQueue's area that hold references beside its list, for the collector.
pub const PRIORITY_REFS: u8 = 1 << COMPARATOR;

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
fn no_element() -> Ret {
    Ret::throw(object::throw_named("java.util.NoSuchElementException", 0))
}

/// `ArrayDeque.<init>()V`, `<init>(I)V` (a size hint), `<init>(Ljava/util/Collection;)V`; LinkedList's the same.
pub unsafe fn init(this: i64) -> i64 {
    unsafe { lang::array_list_init(this) }
}
pub unsafe fn init_capacity(this: i64, _n: i64) -> i64 {
    unsafe { lang::array_list_init(this) }
}
pub unsafe fn init_collection(this: i64, c: i64) -> i64 {
    unsafe { collections::list_init_collection(this, c) }
}
/// `addFirst(…)V`, `offerFirst(…)Z`, `push(…)V`; `addLast(…)V`, `offerLast(…)Z`, `offer(…)Z`, `add(…)Z`: an ArrayDeque refuses null (Java's NullPointerException), a LinkedList takes it.
unsafe fn refuses_null(this: i64) -> bool {
    object::extends(unsafe { object::class_of(this) }, object::id(abi::ARRAY_DEQUE))
}
pub unsafe fn add_first(this: i64, x: i64) -> i64 {
    if x == 0 && unsafe { refuses_null(this) } {
        return npe().thrown;
    }
    unsafe { lang::list(this) }.insert(0, x);
    0
}
pub unsafe fn offer_first(this: i64, x: i64) -> Ret {
    let t = unsafe { add_first(this, x) };
    if t != 0 { Ret::throw(t) } else { Ret::of(1) }
}
pub unsafe fn add_last(this: i64, x: i64) -> i64 {
    if x == 0 && unsafe { refuses_null(this) } {
        return npe().thrown;
    }
    unsafe { lang::list(this) }.push(x);
    0
}
pub unsafe fn offer_last(this: i64, x: i64) -> Ret {
    let t = unsafe { add_last(this, x) };
    if t != 0 { Ret::throw(t) } else { Ret::of(1) }
}
/// `pollFirst()…`, `poll()…` (null when empty); `removeFirst()…`, `remove()…`, `pop()…` (NoSuchElementException when empty); the last's the same.
pub unsafe fn poll_first(this: i64) -> Ret {
    let v = unsafe { lang::list(this) };
    if v.is_empty() { Ret::of(0) } else { Ret::of(v.remove(0)) }
}
pub unsafe fn remove_first(this: i64) -> Ret {
    let v = unsafe { lang::list(this) };
    if v.is_empty() { no_element() } else { Ret::of(v.remove(0)) }
}
pub unsafe fn poll_last(this: i64) -> Ret {
    Ret::of(unsafe { lang::list(this) }.pop().unwrap_or(0))
}
pub unsafe fn remove_last(this: i64) -> Ret {
    match unsafe { lang::list(this) }.pop() {
        Some(x) => Ret::of(x),
        None => no_element(),
    }
}
/// `peekFirst()…`, `peek()…` (null when empty); `getFirst()…`, `element()…` (NoSuchElementException); the last's the same.
pub unsafe fn peek_first(this: i64) -> Ret {
    Ret::of(unsafe { lang::list(this) }.first().copied().unwrap_or(0))
}
pub unsafe fn get_first(this: i64) -> Ret {
    match unsafe { lang::list(this) }.first() {
        Some(&x) => Ret::of(x),
        None => no_element(),
    }
}
pub unsafe fn peek_last(this: i64) -> Ret {
    Ret::of(unsafe { lang::list(this) }.last().copied().unwrap_or(0))
}
pub unsafe fn get_last(this: i64) -> Ret {
    match unsafe { lang::list(this) }.last() {
        Some(&x) => Ret::of(x),
        None => no_element(),
    }
}
/// `removeFirstOccurrence(Ljava/lang/Object;)Z` (and `remove(Ljava/lang/Object;)Z`), `removeLastOccurrence(…)Z`: by `equals`.
pub unsafe fn remove_first_occurrence(this: i64, x: i64) -> Ret {
    unsafe { collections::list_remove_object(this, x) }
}
pub unsafe fn remove_last_occurrence(this: i64, x: i64) -> Ret {
    let v = unsafe { lang::list(this) }.clone();
    for k in (0..v.len()).rev() {
        let same = if x == 0 { v[k] == 0 } else {
            let r = unsafe { crate::jlang::object_equals_dispatch(x, v[k]) };
            if r.thrown != 0 {
                return r;
            }
            r.value != 0
        };
        if same {
            unsafe { lang::list(this) }.remove(k);
            return Ret::of(1);
        }
    }
    Ret::of(0)
}

/// `PriorityQueue.<init>()V`, `<init>(I)V`, `<init>(ILjava/util/Comparator;)V`, `<init>(Ljava/util/Comparator;)V`.
pub unsafe fn pq_init(this: i64) -> i64 {
    unsafe { pq_init_comparator(this, 0) }
}
pub unsafe fn pq_init_capacity(this: i64, _n: i64) -> i64 {
    unsafe { pq_init_comparator(this, 0) }
}
pub unsafe fn pq_init_capacity_comparator(this: i64, _n: i64, cmp: i64) -> i64 {
    unsafe { pq_init_comparator(this, cmp) }
}
pub unsafe fn pq_init_comparator(this: i64, cmp: i64) -> i64 {
    unsafe {
        lang::array_list_init(this);
        set_word(this, COMPARATOR, cmp);
    }
    0
}
/// `PriorityQueue.offer(…)Z`, `add(…)Z`: placed after every element not greater (so equal ones keep their arrival order), found by halving; null refused (Java's).
pub unsafe fn pq_offer(this: i64, x: i64) -> Ret {
    if x == 0 {
        return npe();
    }
    let cmp = unsafe { word(this, COMPARATOR) };
    let v = unsafe { lang::list(this) }.clone();
    let (mut lo, mut hi) = (0usize, v.len());
    while lo < hi {
        let mid = (lo + hi) >> 1;
        let o = unsafe { crate::jutil::compare_with(cmp, v[mid], x) };
        match o {
            Ok(c) if c <= 0 => lo = mid + 1,
            Ok(_) => hi = mid,
            Err(t) => return Ret::throw(t),
        }
    }
    unsafe { lang::list(this) }.insert(lo, x);
    Ret::of(1)
}
/// `PriorityQueue.comparator()…`.
pub unsafe fn pq_comparator(this: i64) -> Ret {
    Ret::of(unsafe { word(this, COMPARATOR) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jstring::{from_str, to_rust};

    /// A deque's two ends, and a priority queue's least first (equal ones in arrival order).
    #[test]
    fn deques_and_priority_queues() {
        unsafe {
            let d = object::new(0);
            init(d);
            add_last(d, 2);
            add_first(d, 1);
            add_last(d, 3);
            assert_eq!((peek_first(d).value, peek_last(d).value), (1, 3));
            assert_eq!(poll_first(d).value, 1);
            assert_eq!(remove_last(d).value, 3);
            assert_eq!(poll_first(d).value, 2);
            assert_eq!(poll_first(d).value, 0);
            assert!(remove_first(d).thrown != 0);
            let q = object::new(0);
            pq_init(q);
            for w in ["pear", "apple", "fig", "apple"] {
                assert_eq!(pq_offer(q, from_str(w)).thrown, 0);
            }
            let got: alloc::vec::Vec<alloc::string::String> = (0..4).map(|_| to_rust(poll_first(q).value)).collect();
            assert_eq!(got, ["apple", "apple", "fig", "pear"]);
        }
    }
}
