//! java.util's collections beyond ArrayList's first members: `ArrayList`'s rest, `HashMap` (LinkedHashMap's too) and `HashSet` (LinkedHashSet's) over one table, and the library's own iterators, entries and views (abi.rs `OWN_CLASSES`) that their members hand out.
//! A table is a Rust `Vec` of (hash, key, value) in insertion order (a set's values 0), its area's word 0, traced and freed by the collector: a key is found by its hash and then `equals`, each the key's class's own (`hashCode` and `equals` overrides reached thru the library's callbacks).
//! The search is linear, which is every map's order of insertion (what LinkedHashMap promises, and within what HashMap promises, none); a map of thousands would want buckets, measured first.
//! An iterator reads its collection live: after the collection changes under it, Java's would throw ConcurrentModificationException, and this one goes on from its place (said here).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jlang};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// A map's or a set's table: (hash, key, value).
pub type Table = Vec<(i32, i64, i64)>;

/// The table of a HashMap or HashSet.
///
/// # Safety
/// `this` is a HashMap or HashSet its constructor ran on.
pub unsafe fn table<'a>(this: i64) -> &'a mut Table {
    unsafe { &mut *(word(this, 0) as *mut Table) }
}

/// A dead map's or set's table freed (the collector's finaliser).
///
/// # Safety
/// `this` is a dead HashMap or HashSet.
pub unsafe fn free_table(this: i64) {
    let p = unsafe { word(this, 0) } as *mut Table;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(this, 0, 0) };
    }
}

/// `HashMap.<init>()V` (and `<init>(I)V`, `<init>(IF)V`: the capacity and load factor are hints, which a linear table has no use for), `HashSet`'s the same.
pub unsafe fn table_init(this: i64) -> i64 {
    unsafe { set_word(this, 0, Box::into_raw(Box::new(Table::new())) as i64) };
    0
}
pub unsafe fn table_init_capacity(this: i64, _capacity: i64) -> i64 {
    unsafe { table_init(this) }
}
pub unsafe fn table_init_load(this: i64, _capacity: i64, _load: f64) -> i64 {
    unsafe { table_init(this) }
}
/// `LinkedHashMap.<init>(IFZ)V`: an access-ordered map is kept in insertion order (its `get` does not move the entry: said here).
pub unsafe fn table_init_order(this: i64, _capacity: i64, _load: f64, _access: i64) -> i64 {
    unsafe { table_init(this) }
}

/// A key's hash (0 for null) as its class has `hashCode`.
unsafe fn hash(key: i64) -> Result<i32, i64> {
    if key == 0 {
        return Ok(0);
    }
    let r = unsafe { jlang::object_hash_dispatch(key) };
    if r.thrown != 0 { Err(r.thrown) } else { Ok(r.value as i32) }
}

/// Where `key` is in the table: the first entry of its hash whose key it equals (by identity, then its class's `equals`).
unsafe fn find(t: &Table, key: i64, h: i32) -> Result<Option<usize>, i64> {
    for (k, &(eh, ek, _)) in t.iter().enumerate() {
        if eh != h {
            continue;
        }
        if ek == key {
            return Ok(Some(k));
        }
        if key != 0 && ek != 0 {
            let r = unsafe { jlang::object_equals_dispatch(key, ek) };
            if r.thrown != 0 {
                return Err(r.thrown);
            }
            if r.value != 0 {
                return Ok(Some(k));
            }
        }
    }
    Ok(None)
}

/// A key's place, or the thrown word of its hashCode or equals.
unsafe fn place(this: i64, key: i64) -> Result<(i32, Option<usize>), i64> {
    let h = unsafe { hash(key) }?;
    let at = unsafe { find(table(this), key, h) }?;
    Ok((h, at))
}

/// Whether a table keeps its keys in their enum's order (an EnumMap's, an EnumSet's), not their insertion's.
fn by_ordinal(this: i64) -> bool {
    let c = unsafe { object::class_of(this) };
    object::table() != 0 && (object::extends(c, object::id(abi::ENUM_MAP)) || object::extends(c, object::id(abi::ENUM_SET)))
}

/// A new entry put in its place: an enum table's by its key's ordinal (every key of one is an Enum), any other's last.
unsafe fn insert(this: i64, e: (i32, i64, i64)) {
    let t = unsafe { table(this) };
    if by_ordinal(this) && e.1 != 0 {
        let ord = |k: i64| unsafe { word(k, 1) };
        let at = t.iter().position(|x| x.1 != 0 && ord(x.1) > ord(e.1)).unwrap_or(t.len());
        t.insert(at, e);
    } else {
        t.push(e);
    }
}

/// `EnumMap.<init>(Ljava/lang/Class;)V`: an empty table kept in the enum's order.
pub unsafe fn enum_map_init(this: i64, _class: i64) -> i64 {
    unsafe { table_init(this) }
}
/// `EnumSet.of(…)Ljava/util/EnumSet;` (one to five elements), `noneOf(Ljava/lang/Class;)…`: a set of the enum, kept in its order.
pub unsafe fn enum_set_of(es: &[i64]) -> Ret {
    let s = object::new(object::id(abi::ENUM_SET));
    unsafe { table_init(s) };
    for &e in es {
        if e == 0 {
            return Ret::throw(object::throw(abi::NULL_POINTER));
        }
        let r = unsafe { set_add(s, e) };
        if r.thrown != 0 {
            return r;
        }
    }
    Ret::of(s)
}
pub unsafe fn enum_set_of1(a: i64) -> Ret {
    unsafe { enum_set_of(&[a]) }
}
pub unsafe fn enum_set_of2(a: i64, b: i64) -> Ret {
    unsafe { enum_set_of(&[a, b]) }
}
pub unsafe fn enum_set_of3(a: i64, b: i64, c: i64) -> Ret {
    unsafe { enum_set_of(&[a, b, c]) }
}
pub unsafe fn enum_set_of4(a: i64, b: i64, c: i64, d: i64) -> Ret {
    unsafe { enum_set_of(&[a, b, c, d]) }
}
pub unsafe fn enum_set_of5(a: i64, b: i64, c: i64, d: i64, e: i64) -> Ret {
    unsafe { enum_set_of(&[a, b, c, d, e]) }
}
pub unsafe fn enum_set_none_of(_class: i64) -> Ret {
    unsafe { enum_set_of(&[]) }
}

/// `HashMap.get(Ljava/lang/Object;)Ljava/lang/Object;`.
pub unsafe fn map_get(this: i64, key: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(k))) => Ret::of(unsafe { table(this) }[k].2),
        Ok((_, None)) => Ret::of(0),
        Err(t) => Ret::throw(t),
    }
}
/// `HashMap.getOrDefault(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;`.
pub unsafe fn map_get_or_default(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(k))) => Ret::of(unsafe { table(this) }[k].2),
        Ok((_, None)) => Ret::of(default),
        Err(t) => Ret::throw(t),
    }
}
/// `HashMap.containsKey(Ljava/lang/Object;)Z`.
pub unsafe fn map_contains_key(this: i64, key: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, at)) => Ret::of(at.is_some() as i64),
        Err(t) => Ret::throw(t),
    }
}
/// `HashMap.put(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;`: the previous value, or null.
pub unsafe fn map_put(this: i64, key: i64, value: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(k))) => {
            let t = unsafe { table(this) };
            let old = t[k].2;
            t[k].2 = value;
            Ret::of(old)
        }
        Ok((h, None)) => {
            unsafe { insert(this, (h, key, value)) };
            Ret::of(0)
        }
        Err(t) => Ret::throw(t),
    }
}
/// `HashMap.putIfAbsent(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;`: the present value, or null after putting.
pub unsafe fn map_put_if_absent(this: i64, key: i64, value: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(k))) if unsafe { table(this) }[k].2 != 0 => Ret::of(unsafe { table(this) }[k].2),
        Ok(_) => unsafe { map_put(this, key, value) },
        Err(t) => Ret::throw(t),
    }
}
/// `HashMap.remove(Ljava/lang/Object;)Ljava/lang/Object;`: the value it had, or null.
pub unsafe fn map_remove(this: i64, key: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(k))) => Ret::of(unsafe { table(this) }.remove(k).2),
        Ok((_, None)) => Ret::of(0),
        Err(t) => Ret::throw(t),
    }
}
/// `HashMap.size()I`, `isEmpty()Z`, `clear()V` (and HashSet's).
pub unsafe fn table_size(this: i64) -> Ret {
    Ret::of(unsafe { table(this) }.len() as i64)
}
pub unsafe fn table_is_empty(this: i64) -> Ret {
    Ret::of(unsafe { table(this) }.is_empty() as i64)
}
pub unsafe fn table_clear(this: i64) -> i64 {
    unsafe { table(this) }.clear();
    0
}
/// `HashMap.putAll(Ljava/util/Map;)V` from another of the library's maps (an app's own Map needs its members thru callbacks, which come later: UnsupportedOperationException says so).
pub unsafe fn map_put_all(this: i64, other: i64) -> i64 {
    if other == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    if is_table(other) {
        let src: Vec<(i32, i64, i64)> = unsafe { table(other) }.clone();
        for (_, k, v) in src {
            let r = unsafe { map_put(this, k, v) };
            if r.thrown != 0 {
                return r.thrown;
            }
        }
        return 0;
    }
    // An app's own map (Guava's, an AbstractMap subclass): its pairs thru its `entrySet()`, each held while in hand.
    let src = match unsafe { crate::jabstract::map_pairs(other) } {
        Ok(v) => v,
        Err(t) => return t,
    };
    let mut thrown = 0;
    for &(k, v) in &src {
        let r = unsafe { map_put(this, k, v) };
        if r.thrown != 0 {
            thrown = r.thrown;
            break;
        }
    }
    let held: Vec<i64> = src.iter().flat_map(|&(k, v)| [k, v]).collect();
    crate::jabstract::release(&held);
    thrown
}

/// Whether an object is one of the library's HashMaps or HashSets (or below them).
fn is_table(obj: i64) -> bool {
    let c = unsafe { object::class_of(obj) };
    [abi::HASH_MAP, abi::HASH_SET, abi::ENUM_MAP, abi::ENUM_SET, abi::WEAK_HASH_MAP, abi::BUNDLE, abi::COW_SET, abi::ARRAY_MAP, abi::ARRAY_SET].iter().any(|&k| object::extends(c, object::id(k)))
}

/// `HashSet.add(Ljava/lang/Object;)Z`: true when it was not there.
pub unsafe fn set_add(this: i64, key: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(_))) => Ret::of(0),
        Ok((h, None)) => {
            unsafe { insert(this, (h, key, 0)) };
            Ret::of(1)
        }
        Err(t) => Ret::throw(t),
    }
}
/// `HashSet.contains(Ljava/lang/Object;)Z`.
pub unsafe fn set_contains(this: i64, key: i64) -> Ret {
    unsafe { map_contains_key(this, key) }
}
/// `HashSet.remove(Ljava/lang/Object;)Z`.
pub unsafe fn set_remove(this: i64, key: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(k))) => {
            unsafe { table(this) }.remove(k);
            Ret::of(1)
        }
        Ok((_, None)) => Ret::of(0),
        Err(t) => Ret::throw(t),
    }
}

/// The elements of one of the library's collections (an ArrayList, a set's keys, a view's), for a member that takes a Collection; None for a collection of the app's own.
pub unsafe fn elements_of(c: i64) -> Option<Vec<i64>> {
    let class = unsafe { object::class_of(c) };
    if crate::lang::is_list_class(class) {
        return Some(unsafe { crate::lang::list(c) }.clone());
    }
    if is_set_class(class) || object::extends(class, object::id(abi::ENUM_SET)) {
        return Some(unsafe { table(c) }.iter().map(|e| e.1).collect());
    }
    if class == object::own_id(abi::OWN_VIEW) {
        return Some(unsafe { view_elements(c) });
    }
    None
}

/// An argument collection's elements, or the thrown word: NullPointerException for null; an app's own collection's thru its `iterator()` (jabstract.rs), let go once gathered: the collection itself holds them while the caller uses them.
unsafe fn elements_arg(c: i64) -> Result<Vec<i64>, i64> {
    if c == 0 {
        return Err(object::throw(abi::NULL_POINTER));
    }
    if let Some(v) = unsafe { elements_of(c) } {
        return Ok(v);
    }
    let v = unsafe { crate::jabstract::gather(c) }?;
    crate::jabstract::release(&v);
    Ok(v)
}

/// `HashSet.<init>(Ljava/util/Collection;)V`, `HashSet.addAll(Ljava/util/Collection;)Z`.
pub unsafe fn set_init_collection(this: i64, c: i64) -> i64 {
    unsafe { table_init(this) };
    unsafe { set_add_all(this, c) }.thrown
}
pub unsafe fn set_add_all(this: i64, c: i64) -> Ret {
    let e = match unsafe { elements_arg(c) } {
        Ok(e) => e,
        Err(t) => return Ret::throw(t),
    };
    let mut changed = 0;
    for x in e {
        let r = unsafe { set_add(this, x) };
        if r.thrown != 0 {
            return r;
        }
        changed |= r.value;
    }
    Ret::of(changed)
}

/// `ArrayList.<init>(I)V`: an empty list (the capacity a hint); `<init>(Ljava/util/Collection;)V`; `addAll(Ljava/util/Collection;)Z`.
pub unsafe fn list_init_capacity(this: i64, _capacity: i64) -> i64 {
    unsafe { crate::lang::array_list_init(this) }
}
pub unsafe fn list_init_collection(this: i64, c: i64) -> i64 {
    unsafe { crate::lang::array_list_init(this) };
    unsafe { list_add_all(this, c) }.thrown
}
pub unsafe fn list_add_all(this: i64, c: i64) -> Ret {
    match unsafe { elements_arg(c) } {
        Ok(e) => {
            let changed = !e.is_empty();
            unsafe { crate::lang::list(this) }.extend(e);
            Ret::of(changed as i64)
        }
        Err(t) => Ret::throw(t),
    }
}
/// `ArrayList.indexOf(Ljava/lang/Object;)I`, `contains(Ljava/lang/Object;)Z`, `remove(Ljava/lang/Object;)Z`: by `equals`.
pub unsafe fn list_index_of(this: i64, x: i64) -> Ret {
    let v = unsafe { crate::lang::list(this) }.clone();
    for (k, e) in v.into_iter().enumerate() {
        if e == x {
            return Ret::of(k as i64);
        }
        if x != 0 && e != 0 {
            let r = unsafe { jlang::object_equals_dispatch(x, e) };
            if r.thrown != 0 {
                return r;
            }
            if r.value != 0 {
                return Ret::of(k as i64);
            }
        }
    }
    Ret::of(-1)
}
pub unsafe fn list_contains(this: i64, x: i64) -> Ret {
    let r = unsafe { list_index_of(this, x) };
    if r.thrown != 0 { r } else { Ret::of((r.value >= 0) as i64) }
}
pub unsafe fn list_remove_object(this: i64, x: i64) -> Ret {
    let r = unsafe { list_index_of(this, x) };
    if r.thrown != 0 || r.value < 0 {
        return Ret { value: 0, thrown: r.thrown };
    }
    unsafe { crate::lang::list(this) }.remove(r.value as usize);
    Ret::of(1)
}
/// `ArrayList.remove(I)Ljava/lang/Object;`, `set(ILjava/lang/Object;)Ljava/lang/Object;`, `add(ILjava/lang/Object;)V`.
/// WHY the bounds tests: the index is the app's, and Java throws for one outside the list.
pub unsafe fn list_remove_at(this: i64, k: i64) -> Ret {
    let v = unsafe { crate::lang::list(this) };
    if k < 0 || k as usize >= v.len() {
        return Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    Ret::of(v.remove(k as usize))
}
pub unsafe fn list_set(this: i64, k: i64, x: i64) -> Ret {
    let v = unsafe { crate::lang::list(this) };
    if k < 0 || k as usize >= v.len() {
        return Ret::throw(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    Ret::of(core::mem::replace(&mut v[k as usize], x))
}
pub unsafe fn list_add_at(this: i64, k: i64, x: i64) -> i64 {
    let v = unsafe { crate::lang::list(this) };
    if k < 0 || k as usize > v.len() {
        return object::throw(abi::INDEX_OUT_OF_BOUNDS);
    }
    v.insert(k as usize, x);
    0
}
/// `ArrayList.isEmpty()Z`.
pub unsafe fn list_is_empty(this: i64) -> Ret {
    Ret::of(unsafe { crate::lang::list(this) }.is_empty() as i64)
}
/// `ArrayList.toArray()[Ljava/lang/Object;`.
pub unsafe fn list_to_array(this: i64) -> Ret {
    let v = unsafe { crate::lang::list(this) }.clone();
    let a = object::new_array(object::id_named("[Ljava.lang.Object;"), v.len(), 8);
    for (k, e) in v.into_iter().enumerate() {
        unsafe { set_word(a, 1 + k, e) };
    }
    Ret::of(a)
}

/// The own iterator's area: word 0 its source, word 1 the next index, word 2 its kind, word 3 the last index returned (-1 for none).
const SOURCE: usize = 0;
const NEXT: usize = 1;
const KIND: usize = 2;
const LAST: usize = 3;
/// What an iterator or a view reads: a list, a table's keys, its values, its entries.
const OF_LIST: i64 = 0;
const OF_KEYS: i64 = 1;
const OF_VALUES: i64 = 2;
const OF_ENTRIES: i64 = 3;
/// An app's list (an AbstractList subclass), read thru its `size()` and `get(int)` (jabstract.rs).
const OF_APP_LIST: i64 = 4;
/// A copy-on-write collection's snapshot (a private ArrayList), read as a list, its `remove` refused.
const OF_SNAPSHOT: i64 = 5;

/// A new iterator over `source` of `kind`.
fn new_iter(source: i64, kind: i64) -> Ret {
    let it = object::new(object::own_id(abi::OWN_ITER));
    unsafe {
        set_word(it, SOURCE, source);
        set_word(it, NEXT, 0);
        set_word(it, KIND, kind);
        set_word(it, LAST, -1);
    }
    Ret::of(it)
}
/// `ArrayList.iterator()Ljava/util/Iterator;` (and `listIterator()`), `HashSet.iterator()`.
pub fn list_iterator(this: i64) -> Ret {
    new_iter(this, OF_LIST)
}
pub fn set_iterator(this: i64) -> Ret {
    new_iter(this, OF_KEYS)
}
/// An iterator over an app's list (`AbstractList.iterator()`).
pub fn app_list_iterator(this: i64) -> Ret {
    new_iter(this, OF_APP_LIST)
}
/// How many elements the source has now.
unsafe fn source_len(src: i64, kind: i64) -> usize {
    if kind == OF_LIST || kind == OF_SNAPSHOT { unsafe { crate::lang::list(src) }.len() } else { unsafe { table(src) }.len() }
}
/// `ferros.android.Iter.hasNext()Z` (and `Enumeration.hasMoreElements()Z`).
pub unsafe fn iter_has_next(this: i64) -> Ret {
    let (src, kind, next) = unsafe { (word(this, SOURCE), word(this, KIND), word(this, NEXT)) };
    if kind == OF_APP_LIST {
        return match unsafe { crate::jabstract::size(src) } {
            Ok(n) => Ret::of((next < n) as i64),
            Err(t) => Ret::throw(t),
        };
    }
    Ret::of(((next as usize) < unsafe { source_len(src, kind) }) as i64)
}
/// `ferros.android.Iter.next()Ljava/lang/Object;` (and `nextElement()`): NoSuchElementException past the end.
pub unsafe fn iter_next(this: i64) -> Ret {
    let (src, kind, next) = unsafe { (word(this, SOURCE), word(this, KIND), word(this, NEXT) as usize) };
    if kind == OF_APP_LIST {
        let more = unsafe { iter_has_next(this) };
        if more.thrown != 0 {
            return more;
        }
        if more.value == 0 {
            return Ret::throw(object::throw_named("java.util.NoSuchElementException", 0));
        }
        return match unsafe { crate::jabstract::get(src, next as i64) } {
            Ok(v) => {
                unsafe {
                    set_word(this, NEXT, next as i64 + 1);
                    set_word(this, LAST, next as i64);
                }
                Ret::of(v)
            }
            Err(t) => Ret::throw(t),
        };
    }
    if next >= unsafe { source_len(src, kind) } {
        return Ret::throw(object::throw_named("java.util.NoSuchElementException", 0));
    }
    unsafe {
        set_word(this, NEXT, next as i64 + 1);
        set_word(this, LAST, next as i64);
    }
    let v = match kind {
        OF_LIST | OF_SNAPSHOT => (unsafe { crate::lang::list(src) })[next],
        OF_KEYS => (unsafe { table(src) })[next].1,
        OF_VALUES => (unsafe { table(src) })[next].2,
        _ => {
            let (_, k, v) = unsafe { table(src) }[next];
            let e = object::new(object::own_id(abi::OWN_ENTRY));
            unsafe {
                set_word(e, 0, k);
                set_word(e, 1, v);
                set_word(e, 2, src);
            }
            e
        }
    };
    Ret::of(v)
}
/// `ferros.android.Iter.remove()V`: the element `next` last returned taken out of its source; IllegalStateException with none.
pub unsafe fn iter_remove(this: i64) -> i64 {
    let (src, kind, last) = unsafe { (word(this, SOURCE), word(this, KIND), word(this, LAST)) };
    if last < 0 {
        return object::throw_named("java.lang.IllegalStateException", 0);
    }
    if kind == OF_SNAPSHOT {
        return object::throw_named("java.lang.UnsupportedOperationException", 0);
    }
    if kind == OF_APP_LIST {
        match unsafe { object::call(abi::REMOVE_AT, src, [last, 0, 0, 0]) } {
            Some(r) if r.thrown != 0 => return r.thrown,
            Some(_) => {}
            None => return object::throw_named("java.lang.UnsupportedOperationException", 0),
        }
    } else if kind == OF_LIST {
        unsafe { crate::lang::list(src) }.remove(last as usize);
    } else {
        unsafe { table(src) }.remove(last as usize);
    }
    unsafe {
        set_word(this, NEXT, last);
        set_word(this, LAST, -1);
    }
    0
}

/// `ferros.android.Entry.getKey()`, `getValue()`, `setValue(v)` (the map's value for the key set too).
pub unsafe fn entry_get_key(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 0) })
}
pub unsafe fn entry_get_value(this: i64) -> Ret {
    Ret::of(unsafe { word(this, 1) })
}
pub unsafe fn entry_set_value(this: i64, v: i64) -> Ret {
    let (k, old, map) = unsafe { (word(this, 0), word(this, 1), word(this, 2)) };
    unsafe { set_word(this, 1, v) };
    let r = unsafe { map_put(map, k, v) };
    if r.thrown != 0 { r } else { Ret::of(old) }
}

/// A new view of a map's keys, values or entries.
fn new_view(map: i64, kind: i64) -> Ret {
    let v = object::new(object::own_id(abi::OWN_VIEW));
    unsafe {
        set_word(v, 0, map);
        set_word(v, 1, kind);
    }
    Ret::of(v)
}
/// `HashMap.keySet()Ljava/util/Set;`, `values()Ljava/util/Collection;`, `entrySet()Ljava/util/Set;`: views that read the map live.
pub fn map_key_set(this: i64) -> Ret {
    new_view(this, OF_KEYS)
}
pub fn map_values(this: i64) -> Ret {
    new_view(this, OF_VALUES)
}
pub fn map_entry_set(this: i64) -> Ret {
    new_view(this, OF_ENTRIES)
}
/// A view's elements now (entries as new Entry objects).
unsafe fn view_elements(v: i64) -> Vec<i64> {
    let (map, kind) = unsafe { (word(v, 0), word(v, 1)) };
    let it = new_iter(map, kind).value;
    let mut out = Vec::new();
    while unsafe { iter_has_next(it) }.value != 0 {
        out.push(unsafe { iter_next(it) }.value);
    }
    out
}
/// `ferros.android.View.iterator()`, `size()`, `isEmpty()`, `contains(Object)` (keys by the map's lookup; values and entries by identity of value, said).
pub unsafe fn view_iterator(this: i64) -> Ret {
    new_iter(unsafe { word(this, 0) }, unsafe { word(this, 1) })
}
pub unsafe fn view_size(this: i64) -> Ret {
    unsafe { table_size(word(this, 0)) }
}
pub unsafe fn view_is_empty(this: i64) -> Ret {
    unsafe { table_is_empty(word(this, 0)) }
}
pub unsafe fn view_contains(this: i64, x: i64) -> Ret {
    let (map, kind) = unsafe { (word(this, 0), word(this, 1)) };
    match kind {
        OF_KEYS => unsafe { map_contains_key(map, x) },
        // A value by `equals`, an entry by its key's lookup and its value's `equals` (Java's).
        OF_VALUES => {
            for (_, _, v) in unsafe { table(map) }.clone() {
                match unsafe { same(x, v) } {
                    Ok(true) => return Ret::of(1),
                    Ok(false) => {}
                    Err(t) => return Ret::throw(t),
                }
            }
            Ret::of(0)
        }
        _ => {
            if x == 0 || unsafe { object::class_of(x) } != object::own_id(abi::OWN_ENTRY) {
                return Ret::of(0);
            }
            let (k, v) = unsafe { (word(x, 0), word(x, 1)) };
            if unsafe { map_contains_key(map, k) }.value == 0 {
                return Ret::of(0);
            }
            let have = unsafe { map_get(map, k) };
            if have.thrown != 0 {
                return have;
            }
            match unsafe { same(v, have.value) } {
                Ok(b) => Ret::of(b as i64),
                Err(t) => Ret::throw(t),
            }
        }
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
/// `ferros.android.View.remove(Ljava/lang/Object;)Z`, `clear()V`, `removeAll(…)Z`, `retainAll(…)Z`: thru the map, as Java's views write thru (a key's mapping removed, a value's first mapping, an entry's mapping where its value matches); `add` and `addAll` are Java's UnsupportedOperationException.
pub unsafe fn view_remove(this: i64, x: i64) -> Ret {
    let (map, kind) = unsafe { (word(this, 0), word(this, 1)) };
    let has = unsafe { view_contains(this, x) };
    if has.thrown != 0 || has.value == 0 {
        return has;
    }
    let key = match kind {
        OF_KEYS => x,
        OF_VALUES => {
            let mut k = 0;
            for (_, kk, v) in unsafe { table(map) }.clone() {
                if unsafe { same(x, v) } == Ok(true) {
                    k = kk;
                    break;
                }
            }
            k
        }
        _ => unsafe { word(x, 0) },
    };
    let r = unsafe { map_remove(map, key) };
    if r.thrown != 0 { r } else { Ret::of(1) }
}
pub unsafe fn view_clear(this: i64) -> i64 {
    unsafe { table_clear(word(this, 0)) }
}
unsafe fn view_filter(this: i64, c: i64, drop_held: bool) -> Ret {
    let held = match unsafe { elements_arg(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let mut changed = 0;
    for x in unsafe { view_elements(this) } {
        let mut is_held = false;
        for &h in &held {
            match unsafe { same(h, x) } {
                Ok(true) => {
                    is_held = true;
                    break;
                }
                Ok(false) => {}
                Err(t) => return Ret::throw(t),
            }
        }
        if is_held == drop_held {
            let r = unsafe { view_remove(this, x) };
            if r.thrown != 0 {
                return r;
            }
            changed |= r.value;
        }
    }
    Ret::of(changed)
}
pub unsafe fn view_remove_all(this: i64, c: i64) -> Ret {
    unsafe { view_filter(this, c, true) }
}
pub unsafe fn view_retain_all(this: i64, c: i64) -> Ret {
    unsafe { view_filter(this, c, false) }
}
pub fn view_add(_this: i64, _x: i64) -> Ret {
    Ret::throw(object::throw_named("java.lang.UnsupportedOperationException", 0))
}
/// `ferros.android.View.equals(Ljava/lang/Object;)Z` (a set's: the same size and every element of the other held), `hashCode()I` (a set's: the sum of its elements' hashes).
pub unsafe fn view_equals(this: i64, other: i64) -> Ret {
    if this == other {
        return Ret::of(1);
    }
    let Some(theirs) = (if other == 0 { None } else { unsafe { elements_of(other) } }) else { return Ret::of(0) };
    if theirs.len() as i64 != unsafe { view_size(this) }.value {
        return Ret::of(0);
    }
    for x in theirs {
        let r = unsafe { view_contains(this, x) };
        if r.thrown != 0 || r.value == 0 {
            return r;
        }
    }
    Ret::of(1)
}
pub unsafe fn view_hash_code(this: i64) -> Ret {
    let mut h: i32 = 0;
    for x in unsafe { view_elements(this) } {
        if x != 0 {
            let r = unsafe { jlang::object_hash_dispatch(x) };
            if r.thrown != 0 {
                return r;
            }
            // Java's int sum wraps: the hash is defined modulo 2^32.
            h = h.wrapping_add(r.value as i32);
        }
    }
    Ret::of(i64::from(h))
}
/// `ferros.android.Entry.equals(Ljava/lang/Object;)Z`, `hashCode()I`: Map.Entry's (key and value equal; the key's hash xor the value's).
pub unsafe fn entry_equals(this: i64, other: i64) -> Ret {
    if other == 0 || unsafe { object::class_of(other) } != unsafe { object::class_of(this) } {
        return Ret::of(0);
    }
    let r = unsafe { same(word(this, 0), word(other, 0)).and_then(|k| if k { same(word(this, 1), word(other, 1)) } else { Ok(false) }) };
    match r {
        Ok(b) => Ret::of(b as i64),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn entry_hash_code(this: i64) -> Ret {
    let h = |x: i64| -> Result<i32, i64> {
        if x == 0 {
            return Ok(0);
        }
        let r = unsafe { jlang::object_hash_dispatch(x) };
        if r.thrown != 0 { Err(r.thrown) } else { Ok(r.value as i32) }
    };
    match (h(unsafe { word(this, 0) }), h(unsafe { word(this, 1) })) {
        (Ok(a), Ok(b)) => Ret::of(i64::from(a ^ b)),
        (Err(t), _) | (_, Err(t)) => Ret::throw(t),
    }
}

/// `Collections.EMPTY_LIST`, `EMPTY_SET`, `EMPTY_MAP`, `emptyList()`, `emptySet()`, `emptyMap()`: an empty collection of the platform's (Java's are immutable; these are not yet: said here).
pub fn empty_list() -> Ret {
    let l = object::new(object::id(abi::ARRAY_LIST));
    unsafe { crate::lang::array_list_init(l) };
    Ret::of(l)
}
pub fn empty_set() -> Ret {
    let s = object::new(object::id(abi::HASH_SET));
    unsafe { table_init(s) };
    Ret::of(s)
}
pub fn empty_map() -> Ret {
    let m = object::new(object::id(abi::HASH_MAP));
    unsafe { table_init(m) };
    Ret::of(m)
}
/// `Collections.unmodifiableList(Ljava/util/List;)Ljava/util/List;` (and Set's, Map's, Collection's): the collection itself (Java's wrapper refuses writes; this one passes them: said here).
pub fn unmodifiable(c: i64) -> Ret {
    if c == 0 { Ret::throw(object::throw(abi::NULL_POINTER)) } else { Ret::of(c) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jstring::from_str;

    /// A map finds a key by its value (two strings of the same text are one key), keeps insertion order, and gives back what it had.
    #[test]
    fn a_map_finds_keys_by_equals() {
        let m = object::new(0);
        unsafe {
            table_init(m);
            assert_eq!(map_put(m, from_str("a"), 1).value, 0);
            assert_eq!(map_put(m, from_str("b"), 2).value, 0);
            assert_eq!(map_put(m, from_str("a"), 3).value, 1);
            assert_eq!(map_get(m, from_str("a")).value, 3);
            assert_eq!(map_get(m, from_str("z")).value, 0);
            assert_eq!(table_size(m).value, 2);
            assert_eq!(map_contains_key(m, 0).value, 0);
            assert_eq!(map_put(m, 0, 9).value, 0);
            assert_eq!(map_get(m, 0).value, 9);
            assert_eq!(map_remove(m, from_str("b")).value, 2);
            let keys: Vec<i64> = table(m).iter().map(|e| e.2).collect();
            assert_eq!(keys, [3, 9]);
        }
    }

    /// A set adds each value once; a list iterator reads the list live and removes thru it.
    #[test]
    fn sets_and_iterators() {
        let s = object::new(0);
        let l = object::new(0);
        unsafe {
            table_init(s);
            assert_eq!(set_add(s, from_str("x")).value, 1);
            assert_eq!(set_add(s, from_str("x")).value, 0);
            assert_eq!(set_contains(s, from_str("x")).value, 1);
            crate::lang::array_list_init(l);
            for v in [10, 20, 30] {
                crate::lang::array_list_add(l, v);
            }
            let it = list_iterator(l).value;
            assert_eq!(iter_next(it).value, 10);
            assert_eq!(iter_next(it).value, 20);
            assert_eq!(iter_remove(it), 0);
            assert_eq!(iter_next(it).value, 30);
            assert_eq!(iter_has_next(it).value, 0);
            assert_eq!(crate::lang::list(l).as_slice(), [10, 30]);
            assert!(iter_next(it).thrown != 0);
        }
    }

    /// toArray(T[]) fills an array long enough (a null after the last), and makes one of the same class for a short one.
    #[test]
    fn to_array_into_an_array() {
        let l = object::new(0);
        unsafe {
            crate::lang::array_list_init(l);
            for v in [10, 20] {
                crate::lang::array_list_add(l, v);
            }
            let long = object::new_array(7, 3, 8);
            set_word(long, 3, 99);
            assert_eq!(list_to_array_typed(l, long).value, long);
            assert_eq!([word(long, 1), word(long, 2), word(long, 3)], [10, 20, 0]);
            let short = object::new_array(7, 1, 8);
            let made = list_to_array_typed(l, short).value;
            assert_ne!(made, short);
            assert_eq!(object::class_of(made), 7);
            assert_eq!([word(made, 0), word(made, 1), word(made, 2)], [2, 10, 20]);
        }
    }
}

/// `HashMap.<init>(Ljava/util/Map;)V` (LinkedHashMap's too): a copy of one of the library's maps.
pub unsafe fn map_init_from(this: i64, other: i64) -> i64 {
    unsafe { table_init(this) };
    unsafe { map_put_all(this, other) }
}

/// `ArrayList.toArray([Ljava/lang/Object;)[Ljava/lang/Object;`: the elements in `a` where it is long enough (a null after them where it is longer, as Java's), else in a new array of `a`'s class.
pub unsafe fn list_to_array_typed(this: i64, a: i64) -> Ret {
    if a == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let v = unsafe { crate::lang::list(this) }.clone();
    let room = unsafe { word(a, 0) } as usize;
    let out = if room >= v.len() { a } else { object::new_array(unsafe { object::class_of(a) }, v.len(), 8) };
    for (k, &e) in v.iter().enumerate() {
        unsafe { set_word(out, 1 + k, e) };
    }
    if room > v.len() && out == a {
        unsafe { set_word(a, 1 + v.len(), 0) };
    }
    Ret::of(out)
}

/// Whether a class keeps its elements as the library's set (a HashSet, a CopyOnWriteArraySet, or an app class below either).
pub fn is_set_class(class: u32) -> bool {
    [abi::HASH_SET, abi::COW_SET, abi::ARRAY_SET].iter().any(|&k| object::extends(class, object::id(k)))
}
/// A copy-on-write collection's iterator (`CopyOnWriteArrayList.iterator()`, `listIterator()`, `CopyOnWriteArraySet.iterator()`): over a snapshot of its elements as they are now, which later changes do not touch, and whose `remove` is Java's UnsupportedOperationException.
pub unsafe fn snapshot_iterator(this: i64) -> Ret {
    let Some(v) = (unsafe { elements_of(this) }) else { return Ret::throw(object::throw(abi::NULL_POINTER)) };
    let copy = object::new(object::id(abi::ARRAY_LIST));
    unsafe {
        crate::lang::array_list_init(copy);
        *crate::lang::list(copy) = v;
    }
    new_iter(copy, OF_SNAPSHOT)
}
/// `CopyOnWriteArrayList.addIfAbsent(Ljava/lang/Object;)Z`: added where no element equals it.
pub unsafe fn list_add_if_absent(this: i64, x: i64) -> Ret {
    let has = unsafe { list_contains(this, x) };
    if has.thrown != 0 || has.value != 0 {
        return Ret { value: 0, thrown: has.thrown };
    }
    unsafe { crate::lang::array_list_add(this, x) };
    Ret::of(1)
}

/// The (key, value) pairs of one of the library's tables, or None for a map that is not one.
pub unsafe fn table_pairs(m: i64) -> Option<Vec<(i64, i64)>> {
    if is_table(m) { Some(unsafe { table(m) }.iter().map(|e| (e.1, e.2)).collect()) } else { None }
}

/// `ArrayMap.keyAt(I)…`, `valueAt(I)…`, `removeAt(I)…` (the entry at that place in the map's order), `indexOfKey(…)I` (its place, -1 where absent).
/// WHY the tests: the index is the app's; Android throws ArrayIndexOutOfBoundsException outside the map.
pub unsafe fn table_key_at(this: i64, i: i64) -> Ret {
    let t = unsafe { table(this) };
    if i < 0 || i as usize >= t.len() {
        return Ret::throw(object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0));
    }
    Ret::of(t[i as usize].1)
}
pub unsafe fn table_value_at(this: i64, i: i64) -> Ret {
    let t = unsafe { table(this) };
    if i < 0 || i as usize >= t.len() {
        return Ret::throw(object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0));
    }
    Ret::of(t[i as usize].2)
}
pub unsafe fn table_remove_at(this: i64, i: i64) -> Ret {
    let t = unsafe { table(this) };
    if i < 0 || i as usize >= t.len() {
        return Ret::throw(object::throw_named("java.lang.ArrayIndexOutOfBoundsException", 0));
    }
    Ret::of(t.remove(i as usize).2)
}
pub unsafe fn table_index_of_key(this: i64, key: i64) -> Ret {
    match unsafe { place(this, key) } {
        Ok((_, Some(i))) => Ret::of(i as i64),
        Ok((_, None)) => Ret::of(-1),
        Err(t) => Ret::throw(t),
    }
}

/// `EnumSet.allOf(Ljava/lang/Class;)…`: every constant of the enum (reflect.rs `enum_constants`); `of(E, E...)…`; `range(E, E)…` (from one to the other in ordinal order, both kept); `copyOf(…)…`; `clone()…`.
pub unsafe fn enum_set_all_of(class: i64) -> Ret {
    if class == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    match unsafe { crate::reflect::enum_constants(object::class_of_object(class)) } {
        Ok(Some(v)) => unsafe { enum_set_of(&v) },
        Ok(None) => Ret::throw(object::throw_named("java.lang.ClassCastException", unsafe { object::class_name(object::class_of_object(class)) })),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn enum_set_of_varargs(first: i64, rest: i64) -> Ret {
    let mut v = alloc::vec![first];
    if rest != 0 {
        for k in 0..unsafe { word(rest, 0) } as usize {
            v.push(unsafe { word(rest, 1 + k) });
        }
    }
    unsafe { enum_set_of(&v) }
}
pub unsafe fn enum_set_range(from: i64, to: i64) -> Ret {
    if from == 0 || to == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let all = match unsafe { crate::reflect::enum_constants(object::class_of(from)) } {
        Ok(Some(v)) => v,
        Ok(None) => alloc::vec![from, to],
        Err(t) => return Ret::throw(t),
    };
    let (a, b) = unsafe { (word(from, crate::util::ORDINAL), word(to, crate::util::ORDINAL)) };
    if a > b {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let picked: Vec<i64> = all.into_iter().filter(|&e| e != 0 && (a..=b).contains(&unsafe { word(e, crate::util::ORDINAL) })).collect();
    unsafe { enum_set_of(&picked) }
}
pub unsafe fn enum_set_copy_of(c: i64) -> Ret {
    match unsafe { elements_arg(c) } {
        Ok(v) => unsafe { enum_set_of(&v) },
        Err(t) => Ret::throw(t),
    }
}
/// `removeAll(Ljava/util/Collection;)Z`, `retainAll(…)Z` of the library's sets: each element held (or not) by the other taken out.
unsafe fn set_filter(this: i64, c: i64, drop_held: bool) -> Ret {
    let held = match unsafe { elements_arg(c) } {
        Ok(v) => v,
        Err(t) => return Ret::throw(t),
    };
    let mut changed = 0;
    for (_, k, _) in unsafe { table(this) }.clone() {
        let mut is_held = false;
        for &h in &held {
            match unsafe { same(h, k) } {
                Ok(true) => {
                    is_held = true;
                    break;
                }
                Ok(false) => {}
                Err(t) => return Ret::throw(t),
            }
        }
        if is_held == drop_held {
            let r = unsafe { set_remove(this, k) };
            if r.thrown != 0 {
                return r;
            }
            changed |= r.value;
        }
    }
    Ret::of(changed)
}
pub unsafe fn set_remove_all(this: i64, c: i64) -> Ret {
    unsafe { set_filter(this, c, true) }
}
pub unsafe fn set_retain_all(this: i64, c: i64) -> Ret {
    unsafe { set_filter(this, c, false) }
}
