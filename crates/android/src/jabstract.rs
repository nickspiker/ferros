//! java.util's skeletal collections for the app's own collections (docs/APK.md "The app's collections"): AbstractCollection's and AbstractList's concrete members, written over the abstract ones the app's subclass defines (`size`, `get`, `iterator`, `add`, `add(int, E)`, `remove(int)`, `set`), each reached thru the library's callbacks; and iteration over any Collection a member takes, the library's own read directly and the app's thru its `iterator()`.
//! Protobuf's lists (AbstractProtobufList) and Guava's immutable collections are such subclasses, on Keep's launch path.
//! A member whose abstract piece the class does not define throws as Java's skeleton does: UnsupportedOperationException for `add`, `set` and `remove`, AbstractMethodError for `size`, `get` and `iterator`.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, collections, jlang, jstring};
use alloc::vec::Vec;

fn npe() -> i64 {
    object::throw(abi::NULL_POINTER)
}
fn unsupported() -> i64 {
    object::throw_named("java.lang.UnsupportedOperationException", 0)
}
fn abstract_method(name: &str) -> i64 {
    object::throw_named("java.lang.AbstractMethodError", jstring::from_str(name))
}
/// A callback on the app's object: its value, or the thrown word (`missing` where the class has no override).
unsafe fn call(cb: usize, obj: i64, args: [i64; 4], missing: impl FnOnce() -> i64) -> Result<i64, i64> {
    match unsafe { object::call(cb, obj, args) } {
        Some(r) if r.thrown != 0 => Err(r.thrown),
        Some(r) => Ok(r.value),
        None => Err(missing()),
    }
}

/// An iterator stepped to its end, `f` given each element; the library's own iterator read directly, the app's thru `hasNext` and `next`; each element held by the library while `f` has it (`next` may allocate, and the element may be in no frame).
pub unsafe fn iterate(it: i64, mut f: impl FnMut(i64) -> Result<(), i64>) -> Result<(), i64> {
    if it == 0 {
        return Err(npe());
    }
    object::keep(it);
    let own = unsafe { object::class_of(it) } == object::own_id(abi::OWN_ITER);
    let r = (|| loop {
        let more = if own { unsafe { collections::iter_has_next(it) }.value } else { unsafe { call(abi::HAS_NEXT, it, [0; 4], || abstract_method("hasNext()")) }? };
        if more == 0 {
            return Ok(());
        }
        let x = if own {
            let r = unsafe { collections::iter_next(it) };
            if r.thrown != 0 {
                return Err(r.thrown);
            }
            r.value
        } else {
            unsafe { call(abi::NEXT, it, [0; 4], || abstract_method("next()")) }?
        };
        object::keep(x);
        let r = f(x);
        object::let_go(x);
        r?;
    })();
    object::let_go(it);
    r
}

/// Every element of a Collection, `f` given each in its order: the library's own collections read directly, the app's thru its `iterator()`.
pub unsafe fn each(c: i64, mut f: impl FnMut(i64) -> Result<(), i64>) -> Result<(), i64> {
    if c == 0 {
        return Err(npe());
    }
    if let Some(v) = unsafe { collections::elements_of(c) } {
        for x in v {
            f(x)?;
        }
        return Ok(());
    }
    let it = unsafe { call(abi::ITERATOR, c, [0; 4], || abstract_method("iterator()")) }?;
    unsafe { iterate(it, f) }
}
/// Every element of a Collection gathered, each held by the library until the caller lets the list go with `release`.
pub unsafe fn gather(c: i64) -> Result<Vec<i64>, i64> {
    let mut out = Vec::new();
    let r = unsafe {
        each(c, |x| {
            object::keep(x);
            out.push(x);
            Ok(())
        })
    };
    if r.is_err() {
        release(&out);
    }
    r.map(|_| out)
}
pub fn release(v: &[i64]) {
    for &x in v {
        object::let_go(x);
    }
}
/// A new Object[] of `v`.
fn array_of(v: &[i64]) -> i64 {
    let a = object::new_array(object::id_named("[Ljava.lang.Object;"), v.len(), 8);
    for (k, &x) in v.iter().enumerate() {
        unsafe { set_word(a, 1 + k, x) };
    }
    a
}
fn ret(r: Result<i64, i64>) -> Ret {
    match r {
        Ok(v) => Ret::of(v),
        Err(t) => Ret::throw(t),
    }
}
/// Whether `a` equals `b` (null equal to null alone), as Java's collections compare.
unsafe fn same(a: i64, b: i64) -> Result<bool, i64> {
    if a == 0 {
        return Ok(b == 0);
    }
    let r = unsafe { jlang::object_equals_dispatch(a, b) };
    if r.thrown != 0 { Err(r.thrown) } else { Ok(r.value != 0) }
}

// ---- AbstractCollection ----

/// The collection's own elements, each held by the library until released: the library's collections read directly, the app's thru its `iterator()` (never `toArray`, which may be the member asking).
unsafe fn own_elements(this: i64) -> Result<Vec<i64>, i64> {
    if let Some(v) = unsafe { collections::elements_of(this) } {
        for &x in &v {
            object::keep(x);
        }
        return Ok(v);
    }
    let it = unsafe { call(abi::ITERATOR, this, [0; 4], || abstract_method("iterator()")) }?;
    let mut out = Vec::new();
    let r = unsafe {
        iterate(it, |x| {
            object::keep(x);
            out.push(x);
            Ok(())
        })
    };
    if r.is_err() {
        release(&out);
    }
    r.map(|_| out)
}
/// `AbstractCollection.toArray()[Ljava/lang/Object;`.
pub unsafe fn collection_to_array(this: i64) -> Ret {
    ret(unsafe { own_elements(this) }.map(|v| {
        let a = array_of(&v);
        release(&v);
        a
    }))
}
/// `AbstractCollection.toArray([Ljava/lang/Object;)[Ljava/lang/Object;`: into `a` where it is long enough (a null after the last where longer), else a new array of `a`'s class.
pub unsafe fn collection_to_array_typed(this: i64, a: i64) -> Ret {
    if a == 0 {
        return Ret::throw(npe());
    }
    let v = match unsafe { own_elements(this) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let room = unsafe { word(a, 0) } as usize;
    let out = if room >= v.len() { a } else { object::new_array(unsafe { object::class_of(a) }, v.len(), 8) };
    for (k, &x) in v.iter().enumerate() {
        unsafe { set_word(out, 1 + k, x) };
    }
    if out == a && room > v.len() {
        unsafe { set_word(a, 1 + v.len(), 0) };
    }
    release(&v);
    Ret::of(out)
}
/// `AbstractCollection.contains(Ljava/lang/Object;)Z`.
pub unsafe fn collection_contains(this: i64, x: i64) -> Ret {
    let mut found = false;
    let r = unsafe {
        each(this, |y| {
            if !found && same(x, y)? {
                found = true;
            }
            Ok(())
        })
    };
    ret(r.map(|_| found as i64))
}
/// `AbstractCollection.containsAll(Ljava/util/Collection;)Z`.
pub unsafe fn collection_contains_all(this: i64, c: i64) -> Ret {
    let want = match unsafe { gather(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let mut all = true;
    for &x in &want {
        let r = unsafe { collection_contains(this, x) };
        if r.thrown != 0 {
            release(&want);
            return r;
        }
        if r.value == 0 {
            all = false;
            break;
        }
    }
    release(&want);
    Ret::of(all as i64)
}
/// `AbstractCollection.add(Ljava/lang/Object;)Z`: Java's skeleton refuses it.
pub fn collection_add(_this: i64, _x: i64) -> Ret {
    Ret::throw(unsupported())
}
/// `AbstractCollection.addAll(Ljava/util/Collection;)Z`: each element thru the class's `add` (an AbstractList's thru `add(int, E)` at the end).
pub unsafe fn collection_add_all(this: i64, c: i64) -> Ret {
    let v = match unsafe { gather(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let mut changed = 0;
    for &x in &v {
        let r = unsafe { add_one(this, x) };
        if r.thrown != 0 {
            release(&v);
            return r;
        }
        changed |= r.value;
    }
    release(&v);
    Ret::of(changed)
}
/// One element added thru the class's `add(E)`, else its `add(int, E)` at its size (AbstractList's `add(E)`), else Java's refusal.
unsafe fn add_one(this: i64, x: i64) -> Ret {
    if let Some(r) = unsafe { object::call(abi::ADD, this, [x, 0, 0, 0]) } {
        return r;
    }
    unsafe { list_add(this, x) }
}
/// `AbstractCollection.toString()Ljava/lang/String;`: "[a, b]", each element's own `toString`, "(this Collection)" for itself, as Java writes it.
pub unsafe fn collection_to_string(this: i64) -> Ret {
    let mut s = alloc::string::String::from("[");
    let mut first = true;
    let r = unsafe {
        each(this, |x| {
            if !first {
                s.push_str(", ");
            }
            first = false;
            if x == this {
                s.push_str("(this Collection)");
            } else if x == 0 {
                s.push_str("null");
            } else {
                let t = unsafe { jlang::object_to_string(x) };
                if t.thrown != 0 {
                    return Err(t.thrown);
                }
                s.push_str(&unsafe { jstring::to_rust(t.value) });
            }
            Ok(())
        })
    };
    s.push(']');
    ret(r.map(|_| jstring::from_str(&s)))
}

// ---- AbstractList ----

/// `AbstractList`'s area: word 0 its `modCount` (Java's protected field, which subclasses count their changes in).
const MOD_COUNT: usize = 0;
/// `AbstractList.modCount:I` and its setter.
pub unsafe fn list_mod_count(this: i64) -> Ret {
    Ret::of(unsafe { word(this, MOD_COUNT) } as i32 as i64)
}
pub unsafe fn list_set_mod_count(this: i64, v: i64) -> i64 {
    unsafe { set_word(this, MOD_COUNT, v as i32 as i64) };
    0
}
/// The app list's size and element thru its `size()` and `get(int)`.
pub unsafe fn size(this: i64) -> Result<i64, i64> {
    unsafe { call(abi::SIZE, this, [0; 4], || abstract_method("size()")) }
}
pub unsafe fn get(this: i64, k: i64) -> Result<i64, i64> {
    unsafe { call(abi::GET, this, [k, 0, 0, 0], || abstract_method("get(int)")) }
}
/// `AbstractList.add(Ljava/lang/Object;)Z`: `add(size(), e)`, the class's; Java's refusal without one.
pub unsafe fn list_add(this: i64, x: i64) -> Ret {
    let n = match unsafe { size(this) } {
        Ok(n) => n,
        Err(t) => return Ret::throw(t),
    };
    ret(unsafe { call(abi::ADD_AT, this, [n, x, 0, 0], unsupported) }.map(|_| 1))
}
/// `AbstractList.add(ILjava/lang/Object;)V`, `set(ILjava/lang/Object;)Ljava/lang/Object;`, `remove(I)Ljava/lang/Object;`: Java's skeleton refuses them.
pub fn list_add_at(_this: i64, _k: i64, _x: i64) -> i64 {
    unsupported()
}
pub fn list_set(_this: i64, _k: i64, _x: i64) -> Ret {
    Ret::throw(unsupported())
}
pub fn list_remove_at(_this: i64, _k: i64) -> Ret {
    Ret::throw(unsupported())
}
/// `AbstractList.addAll(ILjava/util/Collection;)Z`: each element thru `add(int, E)` from `k` on.
pub unsafe fn list_add_all_at(this: i64, k: i64, c: i64) -> Ret {
    let v = match unsafe { gather(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let mut at = k;
    for &x in &v {
        if let Err(t) = unsafe { call(abi::ADD_AT, this, [at, x, 0, 0], unsupported) } {
            release(&v);
            return Ret::throw(t);
        }
        at += 1;
    }
    release(&v);
    Ret::of((!v.is_empty()) as i64)
}
/// `AbstractList.clear()V`: every element removed thru `remove(int)`, from the end.
pub unsafe fn list_clear(this: i64) -> i64 {
    let n = match unsafe { size(this) } {
        Ok(n) => n,
        Err(t) => return t,
    };
    for k in (0..n).rev() {
        if let Err(t) = unsafe { call(abi::REMOVE_AT, this, [k, 0, 0, 0], unsupported) } {
            return t;
        }
    }
    0
}
/// `AbstractList.indexOf(Ljava/lang/Object;)I`, `lastIndexOf(Ljava/lang/Object;)I`, `contains(Ljava/lang/Object;)Z` thru `size()` and `get(int)`.
pub unsafe fn list_index_of(this: i64, x: i64) -> Ret {
    let n = match unsafe { size(this) } {
        Ok(n) => n,
        Err(t) => return Ret::throw(t),
    };
    for k in 0..n {
        let y = match unsafe { get(this, k) } {
            Ok(y) => y,
            Err(t) => return Ret::throw(t),
        };
        match unsafe { same(x, y) } {
            Ok(true) => return Ret::of(k),
            Ok(false) => {}
            Err(t) => return Ret::throw(t),
        }
    }
    Ret::of(-1)
}
pub unsafe fn list_last_index_of(this: i64, x: i64) -> Ret {
    let n = match unsafe { size(this) } {
        Ok(n) => n,
        Err(t) => return Ret::throw(t),
    };
    for k in (0..n).rev() {
        let y = match unsafe { get(this, k) } {
            Ok(y) => y,
            Err(t) => return Ret::throw(t),
        };
        match unsafe { same(x, y) } {
            Ok(true) => return Ret::of(k),
            Ok(false) => {}
            Err(t) => return Ret::throw(t),
        }
    }
    Ret::of(-1)
}
/// `AbstractList.removeAll(Ljava/util/Collection;)Z`, `retainAll(Ljava/util/Collection;)Z`: each element the collection holds (or holds not) removed thru `remove(int)`, from the end.
pub unsafe fn list_remove_all(this: i64, c: i64) -> Ret {
    unsafe { filter(this, c, true) }
}
pub unsafe fn list_retain_all(this: i64, c: i64) -> Ret {
    unsafe { filter(this, c, false) }
}
unsafe fn filter(this: i64, c: i64, drop_held: bool) -> Ret {
    let held = match unsafe { gather(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let n = match unsafe { size(this) } {
        Ok(n) => n,
        Err(t) => {
            release(&held);
            return Ret::throw(t);
        }
    };
    let mut changed = 0;
    for k in (0..n).rev() {
        let y = match unsafe { get(this, k) } {
            Ok(y) => y,
            Err(t) => {
                release(&held);
                return Ret::throw(t);
            }
        };
        let mut is_held = false;
        for &h in &held {
            match unsafe { same(h, y) } {
                Ok(true) => {
                    is_held = true;
                    break;
                }
                Ok(false) => {}
                Err(t) => {
                    release(&held);
                    return Ret::throw(t);
                }
            }
        }
        if is_held == drop_held {
            if let Err(t) = unsafe { call(abi::REMOVE_AT, this, [k, 0, 0, 0], unsupported) } {
                release(&held);
                return Ret::throw(t);
            }
            changed = 1;
        }
    }
    release(&held);
    Ret::of(changed)
}
/// `AbstractList.iterator()Ljava/util/Iterator;`, `listIterator()Ljava/util/ListIterator;`: the library's own iterator over the list thru `size()` and `get(int)` (its `remove` thru `remove(int)`).
pub fn list_iterator(this: i64) -> Ret {
    collections::app_list_iterator(this)
}
/// `AbstractList.equals(Ljava/lang/Object;)Z` against any List: the same elements in the same order.
pub unsafe fn list_equals(this: i64, other: i64) -> Ret {
    if this == other {
        return Ret::of(1);
    }
    if other == 0 {
        return Ret::of(0);
    }
    let a = match unsafe { gather(this) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let b = match unsafe { gather(other) } {
        Ok(v) => v,
        Err(t) => {
            release(&a);
            return Ret::throw(t);
        }
    };
    let mut eq = a.len() == b.len();
    if eq {
        for (&x, &y) in a.iter().zip(b.iter()) {
            match unsafe { same(x, y) } {
                Ok(true) => {}
                Ok(false) => {
                    eq = false;
                    break;
                }
                Err(t) => {
                    release(&a);
                    release(&b);
                    return Ret::throw(t);
                }
            }
        }
    }
    release(&a);
    release(&b);
    Ret::of(eq as i64)
}
/// `AbstractList.hashCode()I`: Java's list hash, 31 times the hash so far plus each element's.
pub unsafe fn list_hash_code(this: i64) -> Ret {
    let mut h: i32 = 1;
    let r = unsafe {
        each(this, |x| {
            let e = if x == 0 { 0 } else {
                let r = unsafe { jlang::object_hash_dispatch(x) };
                if r.thrown != 0 {
                    return Err(r.thrown);
                }
                r.value as i32
            };
            // Java's int arithmetic wraps: the hash is defined modulo 2^32.
            h = h.wrapping_mul(31).wrapping_add(e);
            Ok(())
        })
    };
    ret(r.map(|_| i64::from(h)))
}
