//! Objects as toka lays them (toka/src/dex/abi.rs, dex/classes.rs): a class-id word, then a library class's opaque area of `AREA_WORDS` words, which each class of this library lays out for itself, then an app subclass's fields.
//! The library makes a few objects itself (a canvas, a motion event, the exceptions it throws), with the class ids the app table gives (`set_ids`), so each carries the id the app's code expects; the cap constants are statics of the library, outside the Java heap.
//! They live in the Java heap (gc.rs), allocated without collecting (a library member's arguments are in its caller's frame, but the library's own locals are in none), so the host roots the ones it keeps; in the host tests, where there is no app, each is a leaked box.

use crate::abi;
use alloc::vec::Vec;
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
    let e = new(class);
    crate::jlang::fill(e);
    e
}

/// The app table's address (0 until the host reads it, and in the host tests), for what the library reads of the app's classes: their names, their class objects, their overrides.
static TABLE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Keep the app table's address (the host, once, at launch).
pub fn set_table(at: u64) {
    TABLE.store(at, Ordering::Relaxed);
}

/// The app table's address, 0 before the host set it.
pub fn table() -> usize {
    TABLE.load(Ordering::Relaxed) as usize
}

/// A cell of the app table: a u32, and the address an i32 cell names (an offset from the table).
fn app_u32(off: usize) -> u32 {
    unsafe { ((table() + off) as *const u32).read() }
}
fn app_addr(off: usize) -> usize {
    table().wrapping_add(app_u32(off) as i32 as isize as usize)
}

/// The class table's address.
pub fn classes() -> usize {
    app_addr(abi::APP_CLASSES)
}

/// How many class ids the image has.
pub fn class_count() -> usize {
    app_u32(abi::APP_CLASS_COUNT) as usize
}

/// A class's entry field: a u32, and the address an i32 field names.
fn entry_u32(class: u32, off: usize) -> u32 {
    unsafe { ((classes() + class as usize * abi::CLASS_ENTRY + off) as *const u32).read() }
}
fn entry_addr(class: u32, off: usize) -> usize {
    classes().wrapping_add(entry_u32(class, off) as i32 as isize as usize)
}

/// A class's superclass id (0 for Object's and an interface's).
pub fn superclass(class: u32) -> u32 {
    entry_u32(class, abi::CLASS_SUPER)
}

/// A class's name as `Class.getName` says it: a string object of the image.
pub fn class_name(class: u32) -> i64 {
    entry_addr(class, abi::CLASS_NAME) as i64
}

/// A class's class object, the one `Foo.class` and `getClass()` both give.
pub fn class_object(class: u32) -> i64 {
    entry_addr(class, abi::CLASS_OBJECT) as i64
}

/// The class id a class object stands for (its word after the header).
///
/// # Safety
/// `obj` is a class object of the image.
pub unsafe fn class_of_object(obj: i64) -> u32 {
    unsafe { word(obj, 0) as u32 }
}

/// The class id of the class named `name` (as `Class.getName` says it), or 0 where the image has none: the app table's index by name, searched by halving.
pub fn id_by_name(name: &[u16]) -> u32 {
    if table() == 0 {
        return 0;
    }
    let list = table() + app_u32(abi::APP_BY_NAME) as usize;
    let n = unsafe { (list as *const u32).read() } as usize;
    let id_at = |k: usize| unsafe { ((list + 4 + 4 * k) as *const u32).read() };
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) >> 1;
        let id = id_at(mid);
        let s = unsafe { crate::jstring::units(class_name(id)) };
        match s.cmp(name) {
            core::cmp::Ordering::Equal => return id,
            core::cmp::Ordering::Less => lo = mid + 1,
            core::cmp::Ordering::Greater => hi = mid,
        }
    }
    0
}

/// `id_by_name` of a Rust string (the library's own names: `java.lang.Integer`).
pub fn id_named(name: &str) -> u32 {
    let units: Vec<u16> = name.encode_utf16().collect();
    id_by_name(&units)
}

/// Whether an object of class `class` is a `want` by superclasses (a class test; the library's own, where an app class may stand in for a platform class).
pub fn extends(mut class: u32, want: u32) -> bool {
    if table() == 0 {
        return false;
    }
    while class != 0 {
        if class == want {
            return true;
        }
        class = superclass(class);
    }
    false
}

/// The method an object's class runs for callback `cb` (abi.rs `CALLBACKS`' place), the class table's override, or None where it keeps the library's.
///
/// # Safety
/// `obj` is an object of the image.
pub unsafe fn override_of(obj: i64, cb: usize) -> Option<i64> {
    if table() == 0 {
        return None;
    }
    let class = unsafe { class_of(obj) } as usize;
    unsafe { crate::gc::override_of(classes(), class, cb as u32) }.map(|f| f as i64)
}

/// A trampoline into the app (abi.rs `APP_CALLS`): (method, receiver, a, b, c, d, e, f) to (value, thrown).
type Call = extern "C" fn(i64, i64, i64, i64, i64, i64, i64, i64) -> crate::Ret;

/// Callback `cb` on `obj` with up to four words, where its class overrides it: its value and thrown word; None where the class keeps the library's (the caller runs the library's own).
///
/// # Safety
/// `obj` is an object of the image, and the words are what the callback's proto takes.
pub unsafe fn call(cb: usize, obj: i64, args: [i64; 4]) -> Option<crate::Ret> {
    unsafe { call6(cb, obj, [args[0], args[1], args[2], args[3], 0, 0]) }
}

/// `call` with up to six words (`onLayout(ZIIII)V`'s five).
///
/// # Safety
/// As `call`.
pub unsafe fn call6(cb: usize, obj: i64, a: [i64; 6]) -> Option<crate::Ret> {
    let f = unsafe { override_of(obj, cb) }?;
    let t: Call = unsafe { core::mem::transmute(app_addr(abi::APP_CALLS + 4 * cb)) };
    Some(t(f, obj, a[0], a[1], a[2], a[3], a[4], a[5]))
}

/// A new exception of the class named `name` (`java.lang.IllegalStateException`), its message `message` (a string object, or 0), as the thrown word; a class the image names not is made as the nearest well-known one, RuntimeException.
pub fn throw_named(name: &str, message: i64) -> i64 {
    let mut id = id_named(name);
    if id == 0 {
        id = 4;
    }
    let e = new(id);
    unsafe { set_word(e, crate::jlang::MESSAGE, message) };
    crate::jlang::fill(e);
    e
}

/// `bytes` of the Java heap, zeroed, 8-aligned, without collecting (a string's or an array's body, whose header the caller writes).
pub fn alloc(bytes: usize) -> i64 {
    #[cfg(not(test))]
    {
        crate::gc::global().alloc(bytes, true) as i64
    }
    #[cfg(test)]
    {
        let v: Vec<u64> = alloc::vec![0; bytes.div_ceil(8).max(1)];
        alloc::boxed::Box::leak(v.into_boxed_slice()).as_mut_ptr() as i64
    }
}

/// A new array of `n` elements of `size` bytes each, of class `class` (its id in the image), zeroed.
pub fn new_array(class: u32, n: usize, size: usize) -> i64 {
    let a = alloc(16 + n * size);
    unsafe {
        (a as *mut u64).write(u64::from(class));
        (a as *mut u64).add(1).write(n as u64);
    }
    a
}

/// An array class's element size in bytes (0 for a class that is no array).
pub fn element_size(class: u32) -> u32 {
    entry_u32(class, abi::CLASS_ELEMENT)
}

/// Whether a class is an array of references.
pub fn is_ref_array(class: u32) -> bool {
    entry_u32(class, abi::CLASS_FLAGS) & abi::FLAG_REF_ARRAY != 0
}

/// The manifest's package as a string of the image (the app table's `APP_PACKAGE`), or the empty string before launch.
pub fn package_name() -> i64 {
    if table() == 0 {
        return crate::jstring::from_str("");
    }
    app_addr(abi::APP_PACKAGE) as i64
}

/// An object the library holds outside the Java heap (a queue's runnable, a listener list's entry, a singleton) kept alive: a root of the collector until `let_go`.
pub fn keep(obj: i64) {
    #[cfg(not(test))]
    crate::gc::global().root(obj);
    #[cfg(test)]
    let _ = obj;
}

/// An object `keep` held, no longer the library's root.
pub fn let_go(obj: i64) {
    #[cfg(not(test))]
    crate::gc::global().unroot(obj);
    #[cfg(test)]
    let _ = obj;
}

/// A class's instance size in bytes (the class table's).
pub fn instance_size(class: u32) -> usize {
    entry_u32(class, abi::CLASS_SIZE) as usize
}

/// Whether class `class` implements interface `iface` (its interface table's pairs searched; 0 is no interface).
pub fn implements(class: u32, iface: u32) -> bool {
    if table() == 0 || iface == 0 {
        return false;
    }
    let it = entry_u32(class, abi::CLASS_ITABLE) as i32;
    if it == 0 {
        return false;
    }
    let base = classes().wrapping_add(it as isize as usize);
    let n = unsafe { (base as *const u32).read() } as usize;
    (0..n).any(|k| unsafe { ((base + 8 + 8 * k) as *const u32).read() } == iface)
}

/// The class id of the library's own class `which` (abi.rs `OWN_CLASSES`' place).
pub fn own_id(which: usize) -> u32 {
    if table() == 0 {
        return 0;
    }
    app_u32(abi::APP_OWN_IDS + 4 * which)
}

/// A class's reflection list (`CLASS_FIELDS` or `CLASS_CTORS`): its rows' addresses, each row's words read by the caller.
fn rows(class: u32, field: usize, row: usize) -> Vec<usize> {
    if table() == 0 || entry_u32(class, field) == 0 {
        return Vec::new();
    }
    let list = entry_addr(class, field);
    let n = unsafe { (list as *const u32).read() } as usize;
    (0..n).map(|k| list + 8 + row * k).collect()
}

/// The address an i32 cell at `at` names, an offset from the class table.
fn table_addr(at: usize) -> i64 {
    classes().wrapping_add(unsafe { (at as *const i32).read() } as isize as usize) as i64
}

/// A class's own fields for reflection: (name, type descriptor: string objects; place: offset, or static slot with `FIELD_STATIC`; access flags).
pub fn fields_of(class: u32) -> Vec<(i64, i64, u32, u32)> {
    rows(class, abi::CLASS_FIELDS, 16)
        .into_iter()
        .map(|r| unsafe { (table_addr(r), table_addr(r + 4), ((r + 8) as *const u32).read(), ((r + 12) as *const u32).read()) })
        .collect()
}

/// A class's constructors for reflection: (proto descriptor, a string object; the method's address).
pub fn ctors_of(class: u32) -> Vec<(i64, i64)> {
    rows(class, abi::CLASS_CTORS, 8).into_iter().map(|r| (table_addr(r), table_addr(r + 4))).collect()
}

/// A class initialised (its initializer run if it has one and it has not run): the thrown word.
pub fn initialise(class: u32) -> i64 {
    if table() == 0 || entry_u32(class, abi::CLASS_INIT) == 0 {
        return 0;
    }
    let f = entry_addr(class, abi::CLASS_INIT) as i64;
    invoke(f, &[], true).thrown
}

/// A method of the app called with up to six words (ints and references; a receiver first for an instance method): its value (0 for `void`) and thrown word.
pub fn invoke(method: i64, args: &[i64], void: bool) -> crate::Ret {
    type Invoke = extern "C" fn(i64, i64, i64, i64, i64, i64, i64) -> crate::Ret;
    let mut a = [0i64; 6];
    a[..args.len()].copy_from_slice(args);
    let t: Invoke = unsafe { core::mem::transmute(app_addr(if void { abi::APP_INVOKE_VOID } else { abi::APP_INVOKE })) };
    t(method, a[0], a[1], a[2], a[3], a[4], a[5])
}

/// The APK file at `path` (the app table's `APP_FILES`, sorted by path, searched by halving), or None.
pub fn file(path: &str) -> Option<&'static [u8]> {
    if table() == 0 {
        return None;
    }
    let list = table() + app_u32(abi::APP_FILES) as usize;
    let n = unsafe { (list as *const u32).read() } as usize;
    let row = |k: usize| -> (&'static [u8], &'static [u8]) {
        let r = list + 4 + 16 * k;
        let at = |o: usize| table().wrapping_add(unsafe { ((r + o) as *const i32).read() } as isize as usize);
        let len = |o: usize| unsafe { ((r + o) as *const u32).read() } as usize;
        unsafe { (core::slice::from_raw_parts(at(0) as *const u8, len(4)), core::slice::from_raw_parts(at(8) as *const u8, len(12))) }
    };
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) >> 1;
        let (p, b) = row(mid);
        match p.cmp(path.as_bytes()) {
            core::cmp::Ordering::Equal => return Some(b),
            core::cmp::Ordering::Less => lo = mid + 1,
            core::cmp::Ordering::Greater => hi = mid,
        }
    }
    None
}

/// A static field's 8 bytes by its slot in the statics area.
///
/// # Safety
/// `slot` is a slot of the image's statics area.
pub unsafe fn static_slot(slot: u32) -> i64 {
    unsafe { ((app_addr(abi::APP_STATICS) + 8 * slot as usize) as *const i64).read() }
}
