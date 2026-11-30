//! `SharedPreferences` in the kist's own vault domain (docs/APK.md "Preferences"): each preferences file one VSF document under the key `android/shared_prefs/<name>`, a `pref` section per key (its `key` as text, its value in a field named by its kind: `string`, `int`, `long`, `float`, `boolean`, or `set`'s texts), read at the file's first use and written whole at each `commit` or `apply` (every change reaches the vault before the call returns: the persistence rule).
//! The objects the app holds are the library's own classes (abi.rs `OWN_CLASSES`: `Prefs`, `PrefsEditor`), behind the platform's interfaces.
//! Where the process has no domain (a slot left empty), a file lives for the process only, said on the console once.

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use vsf::VsfType;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};

/// A preference's value, of the kinds SharedPreferences keeps.
#[derive(Clone, Debug, PartialEq)]
pub enum Pref {
    Str(String),
    Int(i32),
    Long(i64),
    Float(f32),
    Bool(bool),
    Set(Vec<String>),
}

/// One preferences file: its name, its entries in the order they were first put, its object (kept), its change listeners (kept).
struct File {
    name: String,
    entries: Vec<(String, Pref)>,
    object: i64,
    listeners: Vec<i64>,
}

/// Every file the process opened (linear: an app opens a handful).
static mut FILES: Vec<File> = Vec::new();

fn files() -> &'static mut Vec<File> {
    unsafe { &mut *core::ptr::addr_of_mut!(FILES) }
}

/// The schema of a preference's section.
fn schema() -> SectionSchema {
    SectionSchema::new("pref")
        .field("key", TypeConstraint::Utf8Text)
        .field("string", TypeConstraint::Utf8Text)
        .field("int", TypeConstraint::AnySigned)
        .field("long", TypeConstraint::AnySigned)
        .field("float", TypeConstraint::AnyFloat)
        .field("boolean", TypeConstraint::AnyUnsigned)
        .field("set", TypeConstraint::Utf8Text)
}

/// A file's document: a `pref` section per entry; None where the builder refuses one (a value VSF does not take).
pub fn encode(entries: &[(String, Pref)], eagle: i64) -> Option<Vec<u8>> {
    let mut b = vsf::VsfBuilder::new().creation_time_oscillations(eagle).provenance_only();
    for (k, v) in entries {
        let s = schema().build().set("key", VsfType::x(k.clone())).ok()?;
        let s = match v {
            Pref::Str(x) => s.set("string", VsfType::x(x.clone())),
            Pref::Int(x) => s.set("int", VsfType::i5(*x)),
            Pref::Long(x) => s.set("long", VsfType::i6(*x)),
            Pref::Float(x) => s.set("float", VsfType::f5(*x)),
            Pref::Bool(x) => s.set("boolean", VsfType::u0(*x)),
            Pref::Set(xs) => s.set_multi("set", xs.iter().map(|x| VsfType::x(x.clone())).collect::<Vec<_>>()),
        }
        .ok()?;
        b = b.add_unboxed("pref", s.encode().ok()?);
    }
    b.build().ok()
}

/// A file's document read back, verified whole: its entries; None for a document that is not one (a section of another name, a key missing, no value).
pub fn decode(doc: &[u8]) -> Option<Vec<(String, Pref)>> {
    let (header, _) = vsf::verification::read_verified(doc, None).ok()?;
    let mut out = Vec::new();
    for f in &header.fields {
        if f.name != "pref" {
            return None;
        }
        // WHY checked and `get`: the offsets are the document's own; a section past its end is no preferences document.
        let bytes = doc.get(f.offset_bytes..f.offset_bytes.checked_add(f.size_bytes)?)?;
        let s = SectionBuilder::parse(schema(), bytes).ok()?;
        let text = |v: &VsfType| match v {
            VsfType::x(t) => Some(t.clone()),
            _ => None,
        };
        let one = |name: &str| s.get_fields(name).first().and_then(|f| f.values.first()).cloned();
        let key = text(&one("key")?)?;
        let v = if let Some(v) = one("string") {
            Pref::Str(text(&v)?)
        } else if let Some(x) = one("int").as_ref().and_then(signed) {
            Pref::Int(x as i32)
        } else if let Some(x) = one("long").as_ref().and_then(signed) {
            Pref::Long(x)
        } else if let Some(VsfType::f5(x)) = one("float") {
            Pref::Float(x)
        } else if let Some(VsfType::u0(x)) = one("boolean") {
            Pref::Bool(x)
        } else if let Some(f) = s.get_fields("set").first() {
            Pref::Set(f.values.iter().filter_map(text).collect())
        } else {
            Pref::Set(Vec::new())
        };
        out.push((key, v));
    }
    Some(out)
}

/// A signed integer of any width VSF wrote it in.
fn signed(v: &VsfType) -> Option<i64> {
    match *v {
        VsfType::i(x) => Some(x as i64),
        VsfType::i3(x) => Some(i64::from(x)),
        VsfType::i4(x) => Some(i64::from(x)),
        VsfType::i5(x) => Some(i64::from(x)),
        VsfType::i6(x) => Some(x),
        _ => None,
    }
}

/// The vault key of a file.
#[cfg(target_os = "none")]
fn store_key(name: &str) -> String {
    if let Some(own) = name.strip_prefix(OWN_PREFIX) {
        return alloc::format!("android/{own}");
    }
    alloc::format!("android/shared_prefs/{name}")
}

/// The domain's capability (the implicit slot 5), or None where the slot is empty.
#[cfg(target_os = "none")]
fn domain() -> Option<u64> {
    let c = ferros_sys::cap(crate::host::grants(), 5);
    (c != 0 && c != ferros_sys::ERR).then_some(c)
}

/// A file's document from the domain, or None where it has none yet.
#[cfg(target_os = "none")]
fn load(name: &str) -> Option<Vec<u8>> {
    let cap = domain()?;
    let key = store_key(name);
    let mut buf = alloc::vec![0u8; 1 << 12];
    loop {
        let n = ferros_sys::store_get(cap, key.as_bytes(), &mut buf)?;
        // A document larger than the buffer answers its length: grown to it and read again.
        if n <= buf.len() {
            buf.truncate(n);
            return Some(buf);
        }
        buf.resize(n, 0);
    }
}
#[cfg(not(target_os = "none"))]
fn load(_name: &str) -> Option<Vec<u8>> {
    None
}

/// A file's document written to the domain: true when the vault took it.
#[cfg(target_os = "none")]
fn save(name: &str, doc: &[u8]) -> bool {
    match domain() {
        Some(cap) => ferros_sys::store_set(cap, store_key(name).as_bytes(), doc),
        None => {
            static mut SAID: bool = false;
            if !unsafe { SAID } {
                crate::say_line("android: no vault domain behind slot 5; preferences live for this process only");
                unsafe { SAID = true };
            }
            false
        }
    }
}
#[cfg(not(target_os = "none"))]
fn save(_name: &str, _doc: &[u8]) -> bool {
    true
}

#[cfg(target_os = "none")]
fn eagle() -> i64 {
    ferros_sys::eagle_now()
}
#[cfg(not(target_os = "none"))]
fn eagle() -> i64 {
    0
}

/// `Prefs`' area: word 0 its file's place in `FILES`.
const FILE: usize = 0;

/// `Context.getSharedPreferences(Ljava/lang/String;I)Landroid/content/SharedPreferences;`: the file of that name (one object per name, as Android's), read from the domain at its first use; the mode (private) is the only one a kist's domain has.
pub unsafe fn get_shared_preferences(_this: i64, name: i64, _mode: i64) -> Ret {
    let name = if name == 0 { String::from("null") } else { unsafe { jstring::to_rust(name) } };
    let fs = files();
    if let Some(f) = fs.iter().find(|f| f.name == name) {
        return Ret::of(f.object);
    }
    let entries = load(&name).and_then(|d| decode(&d)).unwrap_or_default();
    let o = object::new(object::own_id(abi::OWN_PREFS));
    unsafe { set_word(o, FILE, fs.len() as i64) };
    object::keep(o);
    fs.push(File { name, entries, object: o, listeners: Vec::new() });
    Ret::of(o)
}
/// `PreferenceManager.getDefaultSharedPreferences(Landroid/content/Context;)…`: the file `<package>_preferences`, as Android names it.
pub unsafe fn get_default_shared_preferences(context: i64) -> Ret {
    let name = alloc::format!("{}_preferences", unsafe { jstring::to_rust(object::package_name()) });
    unsafe { get_shared_preferences(context, jstring::from_str(&name), 0) }
}

/// The file behind a Prefs object.
unsafe fn file_of(this: i64) -> &'static mut File {
    &mut files()[unsafe { word(this, FILE) } as usize]
}
/// A key's value.
unsafe fn lookup(this: i64, key: i64) -> Option<Pref> {
    let k = unsafe { jstring::to_rust(key) };
    unsafe { file_of(this) }.entries.iter().find(|(x, _)| *x == k).map(|(_, v)| v.clone())
}
/// The ClassCastException Android throws for a key read as a kind it was not put as.
fn wrong_kind() -> i64 {
    object::throw_named("java.lang.ClassCastException", 0)
}
/// `Prefs.getString(Ljava/lang/String;Ljava/lang/String;)…`, `getInt(Ljava/lang/String;I)I`, `getLong(Ljava/lang/String;J)J`, `getFloat(Ljava/lang/String;F)F`, `getBoolean(Ljava/lang/String;Z)Z`, `getStringSet(Ljava/lang/String;Ljava/util/Set;)…`, `contains(Ljava/lang/String;)Z`.
pub unsafe fn get_string(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { lookup(this, key) } {
        None => Ret::of(default),
        Some(Pref::Str(s)) => Ret::of(jstring::from_str(&s)),
        Some(_) => Ret::throw(wrong_kind()),
    }
}
pub unsafe fn get_int(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { lookup(this, key) } {
        None => Ret::of(default),
        Some(Pref::Int(v)) => Ret::of(i64::from(v)),
        Some(_) => Ret::throw(wrong_kind()),
    }
}
pub unsafe fn get_long(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { lookup(this, key) } {
        None => Ret::of(default),
        Some(Pref::Long(v)) => Ret::of(v),
        Some(_) => Ret::throw(wrong_kind()),
    }
}
pub unsafe fn get_float(this: i64, key: i64, default: f64) -> RetF {
    match unsafe { lookup(this, key) } {
        None => RetF { value: default, thrown: 0 },
        Some(Pref::Float(v)) => RetF { value: f64::from(v), thrown: 0 },
        Some(_) => RetF { value: 0., thrown: wrong_kind() },
    }
}
pub unsafe fn get_boolean(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { lookup(this, key) } {
        None => Ret::of(default),
        Some(Pref::Bool(v)) => Ret::of(v as i64),
        Some(_) => Ret::throw(wrong_kind()),
    }
}
pub unsafe fn get_string_set(this: i64, key: i64, default: i64) -> Ret {
    match unsafe { lookup(this, key) } {
        None => Ret::of(default),
        Some(Pref::Set(xs)) => {
            let s = crate::collections::empty_set().value;
            for x in xs {
                let r = unsafe { crate::collections::set_add(s, jstring::from_str(&x)) };
                if r.thrown != 0 {
                    return r;
                }
            }
            Ret::of(s)
        }
        Some(_) => Ret::throw(wrong_kind()),
    }
}
pub unsafe fn contains(this: i64, key: i64) -> Ret {
    Ret::of(unsafe { lookup(this, key) }.is_some() as i64)
}
/// `Prefs.registerOnSharedPreferenceChangeListener(…)V`, `unregister…`: kept, and told of each key a commit changes.
pub unsafe fn register_listener(this: i64, l: i64) -> i64 {
    object::keep(l);
    unsafe { file_of(this) }.listeners.push(l);
    0
}
pub unsafe fn unregister_listener(this: i64, l: i64) -> i64 {
    let ls = &mut unsafe { file_of(this) }.listeners;
    if let Some(k) = ls.iter().rposition(|&x| x == l) {
        ls.remove(k);
        object::let_go(l);
    }
    0
}

/// An editor's area: word 0 its Prefs, word 1 its staged edits (a Rust `Vec`: each key and its new value, None to remove), word 2 1 where `clear` was called.
const PREFS: usize = 0;
const EDITS: usize = 1;
const CLEAR: usize = 2;

type Edits = Vec<(String, Option<Pref>)>;

unsafe fn edits<'a>(e: i64) -> &'a mut Edits {
    unsafe { &mut *(word(e, EDITS) as *mut Edits) }
}
/// A dead editor's edits freed (the collector's finaliser).
///
/// # Safety
/// `e` is a dead PrefsEditor.
pub unsafe fn free_editor(e: i64) {
    let p = unsafe { word(e, EDITS) } as *mut Edits;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(e, EDITS, 0) };
    }
}
/// `Prefs.edit()Landroid/content/SharedPreferences$Editor;`.
pub fn edit(this: i64) -> Ret {
    let e = object::new(object::own_id(abi::OWN_PREFS_EDITOR));
    unsafe {
        set_word(e, PREFS, this);
        set_word(e, EDITS, Box::into_raw(Box::new(Edits::new())) as i64);
        set_word(e, CLEAR, 0);
    }
    Ret::of(e)
}
unsafe fn stage(e: i64, key: i64, v: Option<Pref>) -> Ret {
    let k = if key == 0 { String::from("null") } else { unsafe { jstring::to_rust(key) } };
    unsafe { edits(e) }.push((k, v));
    Ret::of(e)
}
/// `Editor.putString`, `putInt`, `putLong`, `putFloat`, `putBoolean`, `putStringSet`, `remove`, `clear`: staged, each answering the editor.
pub unsafe fn put_string(this: i64, key: i64, v: i64) -> Ret {
    // A null string removes the key, as Android's.
    let p = if v == 0 { None } else { Some(Pref::Str(unsafe { jstring::to_rust(v) })) };
    unsafe { stage(this, key, p) }
}
pub unsafe fn put_int(this: i64, key: i64, v: i64) -> Ret {
    unsafe { stage(this, key, Some(Pref::Int(v as i32))) }
}
pub unsafe fn put_long(this: i64, key: i64, v: i64) -> Ret {
    unsafe { stage(this, key, Some(Pref::Long(v))) }
}
pub unsafe fn put_float(this: i64, key: i64, v: f64) -> Ret {
    unsafe { stage(this, key, Some(Pref::Float(v as f32))) }
}
pub unsafe fn put_boolean(this: i64, key: i64, v: i64) -> Ret {
    unsafe { stage(this, key, Some(Pref::Bool(v != 0))) }
}
pub unsafe fn put_string_set(this: i64, key: i64, set: i64) -> Ret {
    if set == 0 {
        return unsafe { stage(this, key, None) };
    }
    let Some(items) = (unsafe { crate::collections::elements_of(set) }) else {
        return Ret::throw(object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str("a set that is not the platform's")));
    };
    let texts = items.into_iter().filter(|&x| x != 0).map(|x| unsafe { jstring::to_rust(x) }).collect();
    unsafe { stage(this, key, Some(Pref::Set(texts))) }
}
pub unsafe fn remove(this: i64, key: i64) -> Ret {
    unsafe { stage(this, key, None) }
}
pub unsafe fn clear(this: i64) -> Ret {
    unsafe { set_word(this, CLEAR, 1) };
    Ret::of(this)
}

/// The edits applied to the file and the file written to the domain: whether the vault took it, and the keys that changed (for the listeners).
unsafe fn apply_edits(this: i64) -> (bool, Vec<String>) {
    let prefs = unsafe { word(this, PREFS) };
    let f = unsafe { file_of(prefs) };
    let mut changed = Vec::new();
    if unsafe { word(this, CLEAR) } != 0 {
        changed.extend(f.entries.iter().map(|(k, _)| k.clone()));
        f.entries.clear();
        unsafe { set_word(this, CLEAR, 0) };
    }
    for (k, v) in core::mem::take(unsafe { edits(this) }) {
        let at = f.entries.iter().position(|(x, _)| *x == k);
        match (at, v) {
            (Some(i), Some(v)) => {
                if f.entries[i].1 != v {
                    f.entries[i].1 = v;
                    changed.push(k);
                }
            }
            (None, Some(v)) => {
                f.entries.push((k.clone(), v));
                changed.push(k);
            }
            (Some(i), None) => {
                f.entries.remove(i);
                changed.push(k);
            }
            (None, None) => {}
        }
    }
    let ok = encode(&f.entries, eagle()).is_some_and(|d| save(&f.name, &d));
    (ok, changed)
}
/// Each listener told of each changed key, the first exception answered.
unsafe fn tell(this: i64, changed: Vec<String>) -> i64 {
    let prefs = unsafe { word(this, PREFS) };
    let ls = unsafe { file_of(prefs) }.listeners.clone();
    for k in changed {
        let key = jstring::from_str(&k);
        for &l in &ls {
            if let Some(r) = unsafe { object::call(abi::ON_SHARED_PREFERENCE_CHANGED, l, [prefs, key, 0, 0]) } {
                if r.thrown != 0 {
                    return r.thrown;
                }
            }
        }
    }
    0
}
/// `Editor.commit()Z`: written now, true when the vault took it; `apply()V`: the same (written before it returns, as the persistence rule has every change).
pub unsafe fn commit(this: i64) -> Ret {
    let (ok, changed) = unsafe { apply_edits(this) };
    let t = unsafe { tell(this, changed) };
    if t != 0 { Ret::throw(t) } else { Ret::of(ok as i64) }
}
pub unsafe fn apply(this: i64) -> i64 {
    let (_, changed) = unsafe { apply_edits(this) };
    unsafe { tell(this, changed) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file's document round-trips every kind, in order.
    #[test]
    fn a_preferences_document_round_trips() {
        let entries = alloc::vec![
            (String::from("name"), Pref::Str(String::from("Keep"))),
            (String::from("count"), Pref::Int(-7)),
            (String::from("when"), Pref::Long(1 << 40)),
            (String::from("scale"), Pref::Float(0.5)),
            (String::from("on"), Pref::Bool(true)),
            (String::from("tags"), Pref::Set(alloc::vec![String::from("a"), String::from("b")])),
        ];
        let doc = encode(&entries, 9).unwrap();
        assert_eq!(decode(&doc), Some(entries));
        assert_eq!(decode(&encode(&[], 9).unwrap()), Some(Vec::new()));
    }
}

/// `SharedPreferences.getAll()Ljava/util/Map;`: a new map of every key to its value as Java boxes it (String, Integer, Long, Float, Boolean, a Set of Strings), in the order the keys were first put.
pub unsafe fn get_all(this: i64) -> Ret {
    let m = object::new(object::id(abi::HASH_MAP));
    unsafe { crate::collections::table_init(m) };
    for (k, v) in unsafe { file_of(this) }.entries.clone() {
        let boxed = match v {
            Pref::Str(x) => jstring::from_str(&x),
            Pref::Int(x) => crate::jlang::integer_value_of(i64::from(x)).value,
            Pref::Long(x) => crate::jlang::long_value_of(x).value,
            Pref::Float(x) => crate::jlang::float_value_of(f64::from(x)).value,
            Pref::Bool(x) => crate::jlang::boolean_value_of(x as i64).value,
            Pref::Set(xs) => {
                let s = crate::collections::empty_set().value;
                for x in xs {
                    let r = unsafe { crate::collections::set_add(s, jstring::from_str(&x)) };
                    if r.thrown != 0 {
                        return r;
                    }
                }
                s
            }
        };
        let r = unsafe { crate::collections::map_put(m, jstring::from_str(&k), boxed) };
        if r.thrown != 0 {
            return r;
        }
    }
    Ret::of(m)
}

/// The library's own documents of this shape (not a preferences file of the app's): a name under this prefix is stored at `android/<rest>`, beside the app's `shared_prefs`, and no app's file name starts with it (a control character).
const OWN_PREFIX: &str = "\u{1}";
/// One of the library's own documents read (`entries` of `Pref`), by name; empty where it has none.
pub fn own_load(name: &str) -> Vec<(String, Pref)> {
    load(&alloc::format!("{OWN_PREFIX}{name}")).and_then(|d| decode(&d)).unwrap_or_default()
}
/// One of the library's own documents written whole: true when the vault took it.
pub fn own_save(name: &str, entries: &[(String, Pref)]) -> bool {
    encode(entries, eagle()).is_some_and(|d| save(&alloc::format!("{OWN_PREFIX}{name}"), &d))
}
