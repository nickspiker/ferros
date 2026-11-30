//! An app's files (owner, 2026-11-29: "we'll likely need to simulate a regular directory structure in the kist storage domain"; docs/APK.md "Files"): Android's private directories (`files`, `cache`, `no_backup`, `databases`, `code_cache`, `app_<name>`) as a tree of things in the kist's own vault domain (the implicit slot 5, beside SharedPreferences), each directory and each file one thing (`ht`, 32 bytes) stored under its own address, its value a VSF document.
//! A directory's document lists its entries as typed sections (`entry`: `name` as text, `thing` as `ht`, `dir` as a flag); a file's document holds its bytes (`file`: `bytes` as `v`); a path is never stored, only walked: the app's path text (Java's API is text) is split into names at the call and each name looked up in its directory's entries.
//! The roots' things are derived from their names, so the same kist finds them again; every other thing is minted once from 32 bytes of the entropy grant with its parent and name.
//! Every write reaches the vault before the call returns (the persistence rule): a FileOutputStream's `write` rewrites its file's document, a `mkdir`, `createNewFile`, `delete` or `renameTo` its directory's.
//! Paths read as Android's: the app's data directory is `/data/user/0/<package>`, and a path outside it names nothing (`exists` false, a stream's FileNotFoundException).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use vsf::VsfType;
use vsf::schema::{SectionBuilder, SectionSchema, TypeConstraint};

/// The derive-key contexts of the roots' things and of every other thing.
const ROOT_CONTEXT: &str = "ferros android files 2026-11-29 root";
const NODE_CONTEXT: &str = "ferros android files 2026-11-29 node";
/// The roots that exist from the start (Android makes them as it first gives them).
const FIXED_ROOTS: [&str; 5] = ["files", "cache", "no_backup", "databases", "code_cache"];

type Id = [u8; 32];

// ---- the backing: the domain's values by address ----

#[cfg(target_os = "none")]
fn domain() -> Option<u64> {
    let c = ferros_sys::cap(crate::host::grants(), 5);
    (c != 0 && c != ferros_sys::ERR).then_some(c)
}
#[cfg(target_os = "none")]
fn get(id: &Id) -> Option<Vec<u8>> {
    let cap = domain()?;
    let mut buf = alloc::vec![0u8; 1 << 12];
    let n = ferros_sys::store_get_addr(cap, id, &mut buf)?;
    if n <= buf.len() {
        buf.truncate(n);
        return Some(buf);
    }
    // A larger value in pieces.
    // WHY the `min`: one call moves at most STORE_MAX (the kernel refuses more), so the last piece is what is left.
    let mut out = alloc::vec![0u8; n];
    let mut at = 0;
    while at < n {
        let piece = (n - at).min(ferros_sys::STORE_MAX);
        ferros_sys::store_get_addr_at(cap, id, at, &mut out[at..at + piece])?;
        at += piece;
    }
    Some(out)
}
#[cfg(target_os = "none")]
fn put(id: &Id, doc: &[u8]) -> bool {
    match domain() {
        Some(cap) => ferros_sys::store_set_addr(cap, id, doc),
        None => {
            crate::say_line("android: no vault domain behind slot 5; the app's files cannot be kept");
            false
        }
    }
}
#[cfg(target_os = "none")]
fn del(id: &Id) {
    if let Some(cap) = domain() {
        let _ = ferros_sys::store_delete_addr(cap, id);
    }
}
/// The host tests' backing: the values in memory.
#[cfg(not(target_os = "none"))]
static mut MEM: Vec<(Id, Vec<u8>)> = Vec::new();
#[cfg(not(target_os = "none"))]
fn get(id: &Id) -> Option<Vec<u8>> {
    unsafe { (*core::ptr::addr_of!(MEM)).iter().find(|(k, _)| k == id).map(|(_, v)| v.clone()) }
}
#[cfg(not(target_os = "none"))]
fn put(id: &Id, doc: &[u8]) -> bool {
    let m = unsafe { &mut *core::ptr::addr_of_mut!(MEM) };
    match m.iter_mut().find(|(k, _)| k == id) {
        Some(e) => e.1 = doc.to_vec(),
        None => m.push((*id, doc.to_vec())),
    }
    true
}
#[cfg(not(target_os = "none"))]
fn del(id: &Id) {
    unsafe { (*core::ptr::addr_of_mut!(MEM)).retain(|(k, _)| k != id) };
}

#[cfg(target_os = "none")]
fn eagle() -> i64 {
    ferros_sys::eagle_now()
}
#[cfg(not(target_os = "none"))]
fn eagle() -> i64 {
    0
}

// ---- the documents ----

/// One entry of a directory.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub thing: Id,
    pub dir: bool,
}
fn entry_schema() -> SectionSchema {
    SectionSchema::new("entry").field("name", TypeConstraint::Utf8Text).field("thing", TypeConstraint::Thing).field("dir", TypeConstraint::AnyUnsigned)
}
fn file_schema() -> SectionSchema {
    SectionSchema::new("file").field("bytes", TypeConstraint::Wrapped(b'b'))
}
/// A directory's document.
pub fn encode_dir(entries: &[Entry]) -> Option<Vec<u8>> {
    let mut b = vsf::VsfBuilder::new().creation_time_oscillations(eagle()).provenance_only();
    for e in entries {
        let s = entry_schema().build().set("name", VsfType::x(e.name.clone())).ok()?.set("thing", VsfType::ht(e.thing.to_vec())).ok()?.set("dir", VsfType::u0(e.dir)).ok()?;
        b = b.add_unboxed("entry", s.encode().ok()?);
    }
    // An empty directory is a document with no section: VSF needs one field, so it carries an empty marker section.
    if entries.is_empty() {
        b = b.add_unboxed("empty", SectionSchema::new("empty").build().encode().ok()?);
    }
    b.build().ok()
}
/// A directory's document read back, verified whole; None for one that is not a directory's.
pub fn decode_dir(doc: &[u8]) -> Option<Vec<Entry>> {
    let (header, _) = vsf::verification::read_verified(doc, None).ok()?;
    let mut out = Vec::new();
    for f in &header.fields {
        if f.name == "empty" {
            continue;
        }
        if f.name != "entry" {
            return None;
        }
        // WHY checked and `get`: the offsets are the document's own; a section past its end is no directory's document.
        let bytes = doc.get(f.offset_bytes..f.offset_bytes.checked_add(f.size_bytes)?)?;
        let s = SectionBuilder::parse(entry_schema(), bytes).ok()?;
        let one = |n: &str| s.get_fields(n).first().and_then(|f| f.values.first()).cloned();
        let name = match one("name")? {
            VsfType::x(t) => t,
            _ => return None,
        };
        let thing: Id = match one("thing")? {
            VsfType::ht(b) => b.try_into().ok()?,
            _ => return None,
        };
        let dir = matches!(one("dir")?, VsfType::u0(true));
        out.push(Entry { name, thing, dir });
    }
    Some(out)
}
/// A file's document.
pub fn encode_file(bytes: &[u8]) -> Option<Vec<u8>> {
    let s = file_schema().build().set("bytes", VsfType::v(b'b', bytes.to_vec())).ok()?;
    vsf::VsfBuilder::new().creation_time_oscillations(eagle()).provenance_only().add_unboxed("file", s.encode().ok()?).build().ok()
}
/// A file's document read back, verified whole: its bytes.
pub fn decode_file(doc: &[u8]) -> Option<Vec<u8>> {
    let (header, _) = vsf::verification::read_verified(doc, None).ok()?;
    let f = header.fields.iter().find(|f| f.name == "file")?;
    // WHY checked and `get`: as for a directory's.
    let bytes = doc.get(f.offset_bytes..f.offset_bytes.checked_add(f.size_bytes)?)?;
    let s = SectionBuilder::parse(file_schema(), bytes).ok()?;
    match s.get_fields("bytes").first().and_then(|f| f.values.first()) {
        Some(VsfType::v(_, b)) => Some(b.clone()),
        _ => None,
    }
}

// ---- the tree ----

fn root_id(name: &str) -> Id {
    let mut h = blake3::Hasher::new_derive_key(ROOT_CONTEXT);
    h.update(name.as_bytes());
    *h.finalize().as_bytes()
}
/// A new thing for `name` under `parent`: 32 bytes of the entropy grant, then the parent and the name, under the node context.
fn new_id(parent: &Id, name: &str) -> Option<Id> {
    let mut seed = [0u8; 32];
    if !crate::jutil::entropy(&mut seed) {
        return None;
    }
    let mut h = blake3::Hasher::new_derive_key(NODE_CONTEXT);
    h.update(&seed);
    h.update(parent);
    h.update(name.as_bytes());
    Some(*h.finalize().as_bytes())
}
/// A directory's entries: a fixed root's is empty before its first write; any other directory without a document is none.
fn entries(id: &Id, fixed: bool) -> Option<Vec<Entry>> {
    match get(id) {
        Some(doc) => decode_dir(&doc),
        None if fixed => Some(Vec::new()),
        None => None,
    }
}
fn write_dir(id: &Id, e: &[Entry]) -> bool {
    encode_dir(e).is_some_and(|doc| put(id, &doc))
}

/// The app's data directory as Android names it.
fn data_dir() -> String {
    alloc::format!("/data/user/0/{}", unsafe { jstring::to_rust(object::package_name()) })
}
/// A path's names under the data directory (`.` and empty names dropped, `..` taking one back); None for a path outside it.
fn names_of(path: &str) -> Option<Vec<String>> {
    let abs = if path.starts_with('/') { String::from(path) } else { alloc::format!("/{path}") };
    let mut names: Vec<String> = Vec::new();
    for n in abs.split('/') {
        match n {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            n => names.push(String::from(n)),
        }
    }
    let base: Vec<String> = data_dir().split('/').filter(|n| !n.is_empty()).map(String::from).collect();
    if names.len() < base.len() || names[..base.len()] != base[..] {
        return None;
    }
    Some(names.split_off(base.len()))
}

/// What a path names: the data directory itself, a directory or file found, or a name its existing directory has not.
#[derive(Debug, PartialEq)]
pub enum Found {
    Base,
    Node { parent: Option<Id>, id: Id, dir: bool, name: String },
    Absent { parent: Id, name: String },
    Nowhere,
}
/// A root's existence: a fixed one always, `app_<name>` (Context.getDir's) where its document is written.
fn root(name: &str) -> Option<(Id, bool)> {
    let id = root_id(name);
    let fixed = FIXED_ROOTS.contains(&name);
    (fixed || get(&id).is_some()).then_some((id, fixed))
}
/// A path walked from its root, name by name thru each directory's entries.
pub fn find(path: &str) -> Found {
    let Some(names) = names_of(path) else { return Found::Nowhere };
    let Some((first, rest)) = names.split_first() else { return Found::Base };
    let Some((mut id, mut fixed)) = root(first) else {
        return if rest.is_empty() && first.starts_with("app_") { Found::Absent { parent: [0; 32], name: first.clone() } } else { Found::Nowhere };
    };
    let mut parent = None;
    let mut name = first.clone();
    for (k, n) in rest.iter().enumerate() {
        let Some(list) = entries(&id, fixed) else { return Found::Nowhere };
        match list.iter().find(|e| &e.name == n) {
            Some(e) if k + 1 == rest.len() => return Found::Node { parent: Some(id), id: e.thing, dir: e.dir, name: n.clone() },
            Some(e) if e.dir => {
                parent = Some(id);
                id = e.thing;
                fixed = false;
                name = n.clone();
            }
            Some(_) => return Found::Nowhere,
            None if k + 1 == rest.len() => return Found::Absent { parent: id, name: n.clone() },
            None => return Found::Nowhere,
        }
    }
    Found::Node { parent, id, dir: true, name }
}
/// A new entry in directory `parent` (a file or a directory, its document written first): its thing, or None where the vault refused.
fn make(parent: &Id, name: &str, dir: bool) -> Option<Id> {
    let fixed = FIXED_ROOTS.iter().any(|r| root_id(r) == *parent);
    let mut list = entries(parent, fixed)?;
    let id = new_id(parent, name)?;
    let doc = if dir { encode_dir(&[])? } else { encode_file(&[])? };
    if !put(&id, &doc) {
        return None;
    }
    list.push(Entry { name: String::from(name), thing: id, dir });
    write_dir(parent, &list).then_some(id)
}
/// An entry taken out of directory `parent` (its own value deleted after the directory no longer names it).
fn unlink(parent: &Id, name: &str) -> bool {
    let fixed = FIXED_ROOTS.iter().any(|r| root_id(r) == *parent);
    let Some(mut list) = entries(parent, fixed) else { return false };
    let Some(k) = list.iter().position(|e| e.name == name) else { return false };
    let e = list.remove(k);
    if !write_dir(parent, &list) {
        return false;
    }
    del(&e.thing);
    true
}
/// A file's bytes (empty for a file whose document is unreadable: said on the console).
fn read_file(id: &Id) -> Vec<u8> {
    match get(id).and_then(|d| decode_file(&d)) {
        Some(b) => b,
        None => {
            crate::say_line("android: a file's document is missing or not a file's; read as empty");
            Vec::new()
        }
    }
}
fn write_file(id: &Id, bytes: &[u8]) -> bool {
    encode_file(bytes).is_some_and(|doc| put(id, &doc))
}

// ---- java.io.File ----

/// `File`'s area: word 0 its path (a string, Java's normalised form: no repeated or trailing `/`).
const PATH: usize = 0;
/// The words of a File's area that hold references, for the collector.
pub const FILE_REFS: u8 = 1 << PATH;

/// Java's normal form of a path: repeated `/` made one, a trailing `/` dropped (not the root's).
fn normal(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for c in p.chars() {
        if c == '/' && out.ends_with('/') {
            continue;
        }
        out.push(c);
    }
    if out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}
unsafe fn path(f: i64) -> String {
    unsafe { jstring::to_rust(word(f, PATH)) }
}
fn new_file(p: &str) -> i64 {
    let f = object::new(object::id(abi::FILE));
    unsafe { set_word(f, PATH, jstring::from_str(&normal(p))) };
    f
}
fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
fn bool_ret(b: bool) -> Ret {
    Ret::of(b as i64)
}

/// `File.<init>(Ljava/lang/String;)V`, `<init>(Ljava/io/File;Ljava/lang/String;)V`, `<init>(Ljava/lang/String;Ljava/lang/String;)V`.
pub unsafe fn init(this: i64, p: i64) -> i64 {
    if p == 0 {
        return npe().thrown;
    }
    unsafe { set_word(this, PATH, jstring::from_str(&normal(&jstring::to_rust(p)))) };
    0
}
pub unsafe fn init_parent_file(this: i64, parent: i64, child: i64) -> i64 {
    if child == 0 {
        return npe().thrown;
    }
    let c = unsafe { jstring::to_rust(child) };
    let p = if parent == 0 { c } else { alloc::format!("{}/{c}", unsafe { path(parent) }) };
    unsafe { set_word(this, PATH, jstring::from_str(&normal(&p))) };
    0
}
pub unsafe fn init_parent_name(this: i64, parent: i64, child: i64) -> i64 {
    if child == 0 {
        return npe().thrown;
    }
    let c = unsafe { jstring::to_rust(child) };
    let p = if parent == 0 { c } else { alloc::format!("{}/{c}", unsafe { jstring::to_rust(parent) }) };
    unsafe { set_word(this, PATH, jstring::from_str(&normal(&p))) };
    0
}
/// `File.getPath()…`, `toString()…`, `getAbsolutePath()…` (a relative path under `/`, Android's working directory), `getCanonicalPath()…` (`.` and `..` resolved), `getName()…`, `getParent()…`, and the File forms.
pub unsafe fn get_path(this: i64) -> Ret {
    Ret::of(unsafe { word(this, PATH) })
}
fn absolute(p: &str) -> String {
    if p.starts_with('/') { String::from(p) } else { normal(&alloc::format!("/{p}")) }
}
pub unsafe fn get_absolute_path(this: i64) -> Ret {
    Ret::of(jstring::from_str(&absolute(&unsafe { path(this) })))
}
pub unsafe fn get_absolute_file(this: i64) -> Ret {
    Ret::of(new_file(&absolute(&unsafe { path(this) })))
}
fn canonical(p: &str) -> String {
    let abs = absolute(p);
    let mut names: Vec<&str> = Vec::new();
    for n in abs.split('/') {
        match n {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            n => names.push(n),
        }
    }
    alloc::format!("/{}", names.join("/"))
}
pub unsafe fn get_canonical_path(this: i64) -> Ret {
    Ret::of(jstring::from_str(&canonical(&unsafe { path(this) })))
}
pub unsafe fn get_canonical_file(this: i64) -> Ret {
    Ret::of(new_file(&canonical(&unsafe { path(this) })))
}
pub unsafe fn get_name(this: i64) -> Ret {
    let p = unsafe { path(this) };
    Ret::of(jstring::from_str(p.rsplit('/').next().unwrap_or("")))
}
fn parent_of(p: &str) -> Option<String> {
    let k = p.rfind('/')?;
    Some(if k == 0 { String::from("/") } else { String::from(&p[..k]) })
}
pub unsafe fn get_parent(this: i64) -> Ret {
    Ret::of(parent_of(&unsafe { path(this) }).map_or(0, |p| jstring::from_str(&p)))
}
pub unsafe fn get_parent_file(this: i64) -> Ret {
    Ret::of(parent_of(&unsafe { path(this) }).map_or(0, |p| new_file(&p)))
}
/// `File.exists()Z`, `isDirectory()Z`, `isFile()Z`, `canRead()Z`, `canWrite()Z` (an app's own files are its to read and write), `canExecute()Z` (a directory's search right; no file is executable), `isHidden()Z` (a name starting with `.`).
pub unsafe fn exists(this: i64) -> Ret {
    bool_ret(!matches!(find(&unsafe { path(this) }), Found::Absent { .. } | Found::Nowhere))
}
pub unsafe fn is_directory(this: i64) -> Ret {
    bool_ret(matches!(find(&unsafe { path(this) }), Found::Base | Found::Node { dir: true, .. }))
}
pub unsafe fn is_file(this: i64) -> Ret {
    bool_ret(matches!(find(&unsafe { path(this) }), Found::Node { dir: false, .. }))
}
pub unsafe fn can_execute(this: i64) -> Ret {
    unsafe { is_directory(this) }
}
pub unsafe fn is_hidden(this: i64) -> Ret {
    let p = unsafe { path(this) };
    bool_ret(p.rsplit('/').next().is_some_and(|n| n.starts_with('.')))
}
/// `File.length()J`: a file's bytes; 0 for a directory or nothing (Java's).
pub unsafe fn length(this: i64) -> Ret {
    match find(&unsafe { path(this) }) {
        Found::Node { dir: false, id, .. } => Ret::of(read_file(&id).len() as i64),
        _ => Ret::of(0),
    }
}
/// `File.createNewFile()Z`: made where the name is free in an existing directory (true), false where something has it; IOException where the directory is not there (Java's "No such file or directory").
pub unsafe fn create_new_file(this: i64) -> Ret {
    match find(&unsafe { path(this) }) {
        Found::Absent { parent, name } if parent != [0; 32] => match make(&parent, &name, false) {
            Some(_) => Ret::of(1),
            None => Ret::throw(object::throw_named("java.io.IOException", jstring::from_str("the vault did not keep the file"))),
        },
        Found::Node { .. } | Found::Base => Ret::of(0),
        _ => Ret::throw(object::throw_named("java.io.IOException", jstring::from_str("No such file or directory"))),
    }
}
/// `File.mkdir()Z`: made where its parent is there and the name is free; `mkdirs()Z`: every missing directory on the way made.
pub unsafe fn mkdir(this: i64) -> Ret {
    bool_ret(mkdir_path(&unsafe { path(this) }))
}
fn mkdir_path(p: &str) -> bool {
    match find(p) {
        Found::Absent { parent, name } if parent == [0; 32] => write_dir(&root_id(&name), &[]),
        Found::Absent { parent, name } => make(&parent, &name, true).is_some(),
        _ => false,
    }
}
pub unsafe fn mkdirs(this: i64) -> Ret {
    let p = canonical(&unsafe { path(this) });
    if !matches!(find(&p), Found::Absent { .. } | Found::Nowhere) {
        return Ret::of(0);
    }
    // Each prefix in turn, made where it is missing.
    let mut made = false;
    let mut at = String::new();
    for n in p.split('/').filter(|n| !n.is_empty()) {
        at.push('/');
        at.push_str(n);
        if matches!(find(&at), Found::Absent { .. }) {
            if !mkdir_path(&at) {
                return Ret::of(0);
            }
            made = true;
        }
    }
    bool_ret(made && matches!(find(&p), Found::Node { dir: true, .. }))
}
/// `File.delete()Z`: a file, or an empty directory, taken out; false for a directory with entries, a root, or nothing.
pub unsafe fn delete(this: i64) -> Ret {
    match find(&unsafe { path(this) }) {
        Found::Node { parent: Some(parent), id, dir, name } => {
            if dir && entries(&id, false).is_some_and(|e| !e.is_empty()) {
                return Ret::of(0);
            }
            bool_ret(unlink(&parent, &name))
        }
        _ => Ret::of(0),
    }
}
/// `File.list()[Ljava/lang/String;`, `listFiles()[Ljava/io/File;`: a directory's names in the order they were made; null for what is no directory (Java's).
pub unsafe fn list(this: i64) -> Ret {
    let Some(names) = (unsafe { listing(this) }) else { return Ret::of(0) };
    let a = object::new_array(object::id_named("[Ljava.lang.String;"), names.len(), 8);
    for (k, n) in names.iter().enumerate() {
        unsafe { set_word(a, 1 + k, jstring::from_str(n)) };
    }
    Ret::of(a)
}
pub unsafe fn list_files(this: i64) -> Ret {
    let Some(names) = (unsafe { listing(this) }) else { return Ret::of(0) };
    let base = unsafe { path(this) };
    let a = object::new_array(object::id_named("[Ljava.io.File;"), names.len(), 8);
    for (k, n) in names.iter().enumerate() {
        unsafe { set_word(a, 1 + k, new_file(&alloc::format!("{base}/{n}"))) };
    }
    Ret::of(a)
}
unsafe fn listing(this: i64) -> Option<Vec<String>> {
    match find(&unsafe { path(this) }) {
        Found::Base => {
            let mut v: Vec<String> = FIXED_ROOTS.iter().map(|r| String::from(*r)).collect();
            v.retain(|r| get(&root_id(r)).is_some());
            Some(v)
        }
        Found::Node { dir: true, id, parent, .. } => entries(&id, parent.is_none()).map(|e| e.into_iter().map(|x| x.name).collect()),
        _ => None,
    }
}
/// `File.renameTo(Ljava/io/File;)Z`: the entry moved to the other name (its thing unchanged, its bytes not copied) where the destination's directory is there and the name free, or a file there replaced (Java's on Android).
pub unsafe fn rename_to(this: i64, dest: i64) -> Ret {
    if dest == 0 {
        return npe();
    }
    let Found::Node { parent: Some(from_dir), id, dir, name } = find(&unsafe { path(this) }) else { return Ret::of(0) };
    let (to_dir, to_name) = match find(&unsafe { path(dest) }) {
        Found::Absent { parent, name } if parent != [0; 32] => (parent, name),
        Found::Node { parent: Some(p), dir: false, name: n, .. } if !dir => {
            if !unlink(&p, &n) {
                return Ret::of(0);
            }
            (p, n)
        }
        _ => return Ret::of(0),
    };
    // Into the new directory first, then out of the old: a crash between leaves the thing named twice, never lost.
    let fixed_to = FIXED_ROOTS.iter().any(|r| root_id(r) == to_dir);
    let Some(mut list) = entries(&to_dir, fixed_to) else { return Ret::of(0) };
    list.push(Entry { name: to_name, thing: id, dir });
    if !write_dir(&to_dir, &list) {
        return Ret::of(0);
    }
    let fixed_from = FIXED_ROOTS.iter().any(|r| root_id(r) == from_dir);
    let Some(mut old) = entries(&from_dir, fixed_from) else { return Ret::of(0) };
    if let Some(k) = old.iter().position(|e| e.name == name && e.thing == id) {
        old.remove(k);
    }
    bool_ret(write_dir(&from_dir, &old))
}
/// `File.equals(Ljava/lang/Object;)Z`, `hashCode()I`, `compareTo(…)I`: by path, as Java's on Android (case-sensitive; the hash the path's xor 1234321).
pub unsafe fn equals(this: i64, other: i64) -> Ret {
    if other == 0 || unsafe { object::class_of(other) } != unsafe { object::class_of(this) } {
        return Ret::of(0);
    }
    bool_ret(unsafe { path(this) == path(other) })
}
pub unsafe fn hash_code(this: i64) -> Ret {
    let h = unsafe { jstring::hash_code(word(this, PATH)) }.value as i32;
    Ret::of(i64::from(h ^ 1234321))
}
pub unsafe fn compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    unsafe { jstring::compare_to(word(this, PATH), word(other, PATH)) }
}
/// `File.deleteOnExit()V`: a kist never exits on its own (it is stopped), so nothing runs at exit; the file stays, said once.
pub fn delete_on_exit(_this: i64) -> i64 {
    0
}

// ---- the context's directories ----

/// `Context.getFilesDir()…`, `getCacheDir()…`, `getNoBackupFilesDir()…`, `getCodeCacheDir()…`, `getDataDir()…`, `getDatabasePath(Ljava/lang/String;)…`, `getDir(Ljava/lang/String;I)…` (made where missing, Android's `app_<name>`), `getFileStreamPath(Ljava/lang/String;)…`.
fn dir_file(root: &str) -> Ret {
    Ret::of(new_file(&alloc::format!("{}/{root}", data_dir())))
}
pub fn get_files_dir(_this: i64) -> Ret {
    dir_file("files")
}
pub fn get_cache_dir(_this: i64) -> Ret {
    dir_file("cache")
}
pub fn get_no_backup_files_dir(_this: i64) -> Ret {
    dir_file("no_backup")
}
pub fn get_code_cache_dir(_this: i64) -> Ret {
    dir_file("code_cache")
}
pub fn get_data_dir(_this: i64) -> Ret {
    Ret::of(new_file(&data_dir()))
}
pub unsafe fn get_database_path(_this: i64, name: i64) -> Ret {
    if name == 0 {
        return npe();
    }
    let n = unsafe { jstring::to_rust(name) };
    if n.starts_with('/') { Ret::of(new_file(&n)) } else { Ret::of(new_file(&alloc::format!("{}/databases/{n}", data_dir()))) }
}
pub unsafe fn get_dir(_this: i64, name: i64, _mode: i64) -> Ret {
    if name == 0 {
        return npe();
    }
    let root = alloc::format!("app_{}", unsafe { jstring::to_rust(name) });
    let id = root_id(&root);
    if get(&id).is_none() && !write_dir(&id, &[]) {
        return Ret::throw(object::throw_named("java.lang.IllegalStateException", jstring::from_str("the vault did not keep the directory")));
    }
    dir_file(&root)
}
pub unsafe fn get_file_stream_path(_this: i64, name: i64) -> Ret {
    if name == 0 {
        return npe();
    }
    Ret::of(new_file(&alloc::format!("{}/files/{}", data_dir(), unsafe { jstring::to_rust(name) })))
}
/// `Context.deleteFile(Ljava/lang/String;)Z`, `fileList()[Ljava/lang/String;`: in the files directory.
pub unsafe fn delete_file(this: i64, name: i64) -> Ret {
    let f = unsafe { get_file_stream_path(this, name) };
    if f.thrown != 0 {
        return f;
    }
    unsafe { delete(f.value) }
}
pub unsafe fn file_list(this: i64) -> Ret {
    unsafe { list(get_files_dir(this).value) }
}
/// `Context.getExternalFilesDir(Ljava/lang/String;)…`, `getExternalCacheDir()…`: ferros has no shared external storage, null (Android's when it is not mounted); the `…Dirs` forms an empty array.
pub fn no_external(_this: i64, _kind: i64) -> Ret {
    Ret::of(0)
}
pub fn no_external_dirs(_this: i64) -> Ret {
    Ret::of(object::new_array(object::id_named("[Ljava.io.File;"), 0, 8))
}
pub fn no_external_dirs_of(_this: i64, _kind: i64) -> Ret {
    no_external_dirs(0)
}
/// `File.getFreeSpace()J`, `getTotalSpace()J`, `getUsableSpace()J`: the vault's room is not told to a kist yet; 0, Java's answer for a path it cannot size.
pub fn no_space(_this: i64) -> Ret {
    Ret::of(0)
}

// ---- streams ----

/// An open file stream's state: its thing, its bytes (read whole at open: a file is one document), where it is, whether it is closed.
pub struct Stream {
    id: Id,
    bytes: Vec<u8>,
    at: usize,
    closed: bool,
    mark: usize,
}
/// A stream's area: word 0 its `Stream` (a Rust box, freed with it).
const STREAM: usize = 0;
unsafe fn stream<'a>(s: i64) -> Option<&'a mut Stream> {
    let p = unsafe { word(s, STREAM) } as *mut Stream;
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}
/// A stream's state freed (the collector, when the stream dies).
pub unsafe fn free_stream(s: i64) {
    let p = unsafe { word(s, STREAM) } as *mut Stream;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(s, STREAM, 0) };
    }
}
fn not_found(p: &str, why: &str) -> i64 {
    object::throw_named("java.io.FileNotFoundException", jstring::from_str(&alloc::format!("{p}: open failed: {why}")))
}
fn closed() -> i64 {
    object::throw_named("java.io.IOException", jstring::from_str("Stream Closed"))
}

/// `FileOutputStream.<init>(Ljava/io/File;)V`, `<init>(Ljava/io/File;Z)V`, `<init>(Ljava/lang/String;)V`, `<init>(Ljava/lang/String;Z)V`: the file made where missing, emptied unless appending; FileNotFoundException where its directory is not there or it is a directory (Android's ENOENT and EISDIR).
unsafe fn open_out(this: i64, p: &str, append: bool) -> i64 {
    let id = match find(p) {
        Found::Node { dir: false, id, .. } => id,
        Found::Node { dir: true, .. } | Found::Base => return not_found(p, "EISDIR (Is a directory)"),
        Found::Absent { parent, name } if parent != [0; 32] => match make(&parent, &name, false) {
            Some(id) => id,
            None => return not_found(p, "EIO (the vault did not keep it)"),
        },
        _ => return not_found(p, "ENOENT (No such file or directory)"),
    };
    let bytes = if append { read_file(&id) } else { Vec::new() };
    if !append && !write_file(&id, &[]) {
        return not_found(p, "EIO (the vault did not keep it)");
    }
    let at = bytes.len();
    unsafe { set_word(this, STREAM, Box::into_raw(Box::new(Stream { id, bytes, at, closed: false, mark: 0 })) as i64) };
    0
}
pub unsafe fn out_init_file(this: i64, f: i64) -> i64 {
    if f == 0 {
        return npe().thrown;
    }
    unsafe { open_out(this, &path(f), false) }
}
pub unsafe fn out_init_file_append(this: i64, f: i64, append: i64) -> i64 {
    if f == 0 {
        return npe().thrown;
    }
    unsafe { open_out(this, &path(f), append != 0) }
}
pub unsafe fn out_init_name(this: i64, p: i64) -> i64 {
    if p == 0 {
        return npe().thrown;
    }
    unsafe { open_out(this, &normal(&jstring::to_rust(p)), false) }
}
pub unsafe fn out_init_name_append(this: i64, p: i64, append: i64) -> i64 {
    if p == 0 {
        return npe().thrown;
    }
    unsafe { open_out(this, &normal(&jstring::to_rust(p)), append != 0) }
}
/// Bytes appended to an output stream and the file's document rewritten (each write reaches the vault, as a FileOutputStream's write reaches the file).
unsafe fn out_bytes(this: i64, b: &[u8]) -> i64 {
    let Some(s) = (unsafe { stream(this) }) else { return closed() };
    if s.closed {
        return closed();
    }
    s.bytes.extend_from_slice(b);
    s.at = s.bytes.len();
    if write_file(&s.id, &s.bytes) { 0 } else { object::throw_named("java.io.IOException", jstring::from_str("the vault did not keep the write")) }
}
/// A byte[]'s bytes `off` to `off + len`; IndexOutOfBoundsException outside it (Java's).
/// WHY the test: the offset and length are the app's.
unsafe fn slice<'a>(b: i64, off: i64, len: i64) -> Result<&'a mut [u8], i64> {
    if b == 0 {
        return Err(npe().thrown);
    }
    let n = unsafe { word(b, 0) };
    if off < 0 || len < 0 || off > n - len {
        return Err(object::throw(abi::INDEX_OUT_OF_BOUNDS));
    }
    Ok(unsafe { core::slice::from_raw_parts_mut((b as *mut u8).add(16 + off as usize), len as usize) })
}
/// `FileOutputStream.write(I)V`, `write([B)V`, `write([BII)V`, `flush()V` (every write is in the vault already), `close()V`.
pub unsafe fn out_write_byte(this: i64, b: i64) -> i64 {
    unsafe { out_bytes(this, &[b as u8]) }
}
pub unsafe fn out_write_all(this: i64, b: i64) -> i64 {
    if b == 0 {
        return npe().thrown;
    }
    unsafe { out_write_range(this, b, 0, word(b, 0)) }
}
pub unsafe fn out_write_range(this: i64, b: i64, off: i64, len: i64) -> i64 {
    match unsafe { slice(b, off, len) } {
        Ok(s) => {
            let copy = s.to_vec();
            unsafe { out_bytes(this, &copy) }
        }
        Err(t) => t,
    }
}
pub fn out_flush(_this: i64) -> i64 {
    0
}
pub unsafe fn stream_close(this: i64) -> i64 {
    if let Some(s) = unsafe { stream(this) } {
        s.closed = true;
    }
    0
}

/// `FileInputStream.<init>(Ljava/io/File;)V`, `<init>(Ljava/lang/String;)V`: the file's bytes read; FileNotFoundException where there is none or it is a directory.
unsafe fn open_in(this: i64, p: &str) -> i64 {
    let id = match find(p) {
        Found::Node { dir: false, id, .. } => id,
        Found::Node { dir: true, .. } | Found::Base => return not_found(p, "EISDIR (Is a directory)"),
        _ => return not_found(p, "ENOENT (No such file or directory)"),
    };
    let bytes = read_file(&id);
    unsafe { set_word(this, STREAM, Box::into_raw(Box::new(Stream { id, bytes, at: 0, closed: false, mark: 0 })) as i64) };
    0
}
pub unsafe fn in_init_file(this: i64, f: i64) -> i64 {
    if f == 0 {
        return npe().thrown;
    }
    unsafe { open_in(this, &path(f)) }
}
pub unsafe fn in_init_name(this: i64, p: i64) -> i64 {
    if p == 0 {
        return npe().thrown;
    }
    unsafe { open_in(this, &normal(&jstring::to_rust(p))) }
}
/// `FileInputStream.read()I` (-1 at the end), `read([B)I`, `read([BII)I` (-1 at the end, 0 for a length of 0), `available()I`, `skip(J)J`.
pub unsafe fn in_read_byte(this: i64) -> Ret {
    let Some(s) = (unsafe { stream(this) }) else { return Ret::throw(closed()) };
    if s.closed {
        return Ret::throw(closed());
    }
    if s.at >= s.bytes.len() {
        return Ret::of(-1);
    }
    s.at += 1;
    Ret::of(i64::from(s.bytes[s.at - 1]))
}
pub unsafe fn in_read_all(this: i64, b: i64) -> Ret {
    if b == 0 {
        return npe();
    }
    unsafe { in_read_range(this, b, 0, word(b, 0)) }
}
pub unsafe fn in_read_range(this: i64, b: i64, off: i64, len: i64) -> Ret {
    let dst = match unsafe { slice(b, off, len) } {
        Ok(d) => d,
        Err(t) => return Ret::throw(t),
    };
    let Some(s) = (unsafe { stream(this) }) else { return Ret::throw(closed()) };
    if s.closed {
        return Ret::throw(closed());
    }
    if dst.is_empty() {
        return Ret::of(0);
    }
    let left = s.bytes.len() - s.at;
    if left == 0 {
        return Ret::of(-1);
    }
    // WHY the `min`: a read gives what the buffer holds or what is left, whichever is less (Java's contract), never past either.
    let n = left.min(dst.len());
    dst[..n].copy_from_slice(&s.bytes[s.at..s.at + n]);
    s.at += n;
    Ret::of(n as i64)
}
pub unsafe fn in_available(this: i64) -> Ret {
    match unsafe { stream(this) } {
        Some(s) if !s.closed => Ret::of((s.bytes.len() - s.at) as i64),
        _ => Ret::throw(closed()),
    }
}
pub unsafe fn in_skip(this: i64, n: i64) -> Ret {
    let Some(s) = (unsafe { stream(this) }) else { return Ret::throw(closed()) };
    if n <= 0 {
        return Ret::of(0);
    }
    // WHY the `min`: a skip stops at the end (Java's contract), and `n` is the app's.
    let k = (s.bytes.len() - s.at).min(n as usize);
    s.at += k;
    Ret::of(k as i64)
}
/// `InputStream.mark(I)V`, `reset()V`, `markSupported()Z` on a file's stream: its bytes are all at hand, so a mark is kept and supported.
pub unsafe fn in_mark(this: i64, _limit: i64) -> i64 {
    if let Some(s) = unsafe { stream(this) } {
        s.mark = s.at;
    }
    0
}
pub unsafe fn in_reset(this: i64) -> i64 {
    match unsafe { stream(this) } {
        Some(s) => {
            s.at = s.mark;
            0
        }
        None => closed(),
    }
}

/// `Context.openFileOutput(Ljava/lang/String;I)…` (MODE_APPEND 0x8000 appends), `openFileInput(Ljava/lang/String;)…`: in the files directory; a name with `/` is Android's IllegalArgumentException.
pub unsafe fn open_file_output(this: i64, name: i64, mode: i64) -> Ret {
    let f = unsafe { stream_path(this, name) };
    let Ok(p) = f else { return Ret::throw(f.unwrap_err()) };
    let s = object::new(object::id(abi::FILE_OUTPUT));
    let t = unsafe { open_out(s, &p, mode & 0x8000 != 0) };
    if t != 0 { Ret::throw(t) } else { Ret::of(s) }
}
pub unsafe fn open_file_input(this: i64, name: i64) -> Ret {
    let f = unsafe { stream_path(this, name) };
    let Ok(p) = f else { return Ret::throw(f.unwrap_err()) };
    let s = object::new(object::id(abi::FILE_INPUT));
    let t = unsafe { open_in(s, &p) };
    if t != 0 { Ret::throw(t) } else { Ret::of(s) }
}
unsafe fn stream_path(_this: i64, name: i64) -> Result<String, i64> {
    if name == 0 {
        return Err(npe().thrown);
    }
    let n = unsafe { jstring::to_rust(name) };
    if n.contains('/') {
        return Err(object::throw_named("java.lang.IllegalArgumentException", jstring::from_str(&alloc::format!("File {n} contains a path separator"))));
    }
    Ok(alloc::format!("{}/files/{n}", data_dir()))
}

// ---- java.io's base streams, for an app's own subclasses ----

/// `OutputStream.write([B)V`, `write([BII)V` as Java's base class has them: each byte thru the class's `write(int)` (the app's), a file stream's directly; `flush()V`, `close()V`: nothing (Java's).
pub unsafe fn base_write_all(this: i64, b: i64) -> i64 {
    if b == 0 {
        return npe().thrown;
    }
    unsafe { base_write_range(this, b, 0, word(b, 0)) }
}
pub unsafe fn base_write_range(this: i64, b: i64, off: i64, len: i64) -> i64 {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_OUTPUT)) {
        return unsafe { out_write_range(this, b, off, len) };
    }
    if let Some(r) = unsafe { object::call(abi::WRITE_RANGE, this, [b, off, len, 0]) } {
        return r.thrown;
    }
    let bytes = match unsafe { slice(b, off, len) } {
        Ok(s) => s.to_vec(),
        Err(t) => return t,
    };
    for x in bytes {
        match unsafe { object::call(abi::WRITE_BYTE, this, [i64::from(x as i8), 0, 0, 0]) } {
            Some(r) if r.thrown != 0 => return r.thrown,
            Some(_) => {}
            None => return object::throw_named("java.lang.AbstractMethodError", jstring::from_str("write(int)")),
        }
    }
    0
}
pub fn base_nothing(_this: i64) -> i64 {
    0
}
/// `InputStream.read([B)I`, `read([BII)I` as Java's base class has them: thru the class's `read()` (the app's) byte by byte until it ends, a file stream's directly; `available()I` 0, `skip(J)J` by reading, `markSupported()Z` false, `mark(I)V` nothing, `reset()V` Java's IOException, `close()V` nothing.
pub unsafe fn base_read_all(this: i64, b: i64) -> Ret {
    if b == 0 {
        return npe();
    }
    unsafe { base_read_range(this, b, 0, word(b, 0)) }
}
pub unsafe fn base_read_range(this: i64, b: i64, off: i64, len: i64) -> Ret {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)) {
        return unsafe { in_read_range(this, b, off, len) };
    }
    if let Some(r) = unsafe { object::call(abi::READ_RANGE, this, [b, off, len, 0]) } {
        return r;
    }
    let dst = match unsafe { slice(b, off, len) } {
        Ok(d) => d,
        Err(t) => return Ret::throw(t),
    };
    if dst.is_empty() {
        return Ret::of(0);
    }
    let mut n = 0;
    while n < dst.len() {
        let r = match unsafe { object::call(abi::READ_BYTE, this, [0; 4]) } {
            Some(r) => r,
            None => return Ret::throw(object::throw_named("java.lang.AbstractMethodError", jstring::from_str("read()"))),
        };
        if r.thrown != 0 {
            return r;
        }
        if r.value < 0 {
            break;
        }
        dst[n] = r.value as u8;
        n += 1;
    }
    Ret::of(if n == 0 { -1 } else { n as i64 })
}
pub unsafe fn base_read_byte(this: i64) -> Ret {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)) {
        return unsafe { in_read_byte(this) };
    }
    Ret::throw(object::throw_named("java.lang.AbstractMethodError", jstring::from_str("read()")))
}
pub unsafe fn base_available(this: i64) -> Ret {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)) {
        return unsafe { in_available(this) };
    }
    Ret::of(0)
}
pub unsafe fn base_skip(this: i64, n: i64) -> Ret {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)) {
        return unsafe { in_skip(this, n) };
    }
    let mut k = 0;
    while k < n {
        let r = unsafe { base_read_byte(this) };
        if r.thrown != 0 {
            return r;
        }
        if r.value < 0 {
            break;
        }
        k += 1;
    }
    Ret::of(k)
}
pub unsafe fn base_mark_supported(this: i64) -> Ret {
    bool_ret(object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)))
}
pub unsafe fn base_mark(this: i64, limit: i64) -> i64 {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)) {
        return unsafe { in_mark(this, limit) };
    }
    0
}
pub unsafe fn base_reset(this: i64) -> i64 {
    if object::extends(unsafe { object::class_of(this) }, object::id(abi::FILE_INPUT)) {
        return unsafe { in_reset(this) };
    }
    object::throw_named("java.io.IOException", jstring::from_str("mark/reset not supported"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree's documents round-trip, and the tree walks, makes, renames and deletes as a directory structure does (the host's backing in memory, its package name empty: the data directory `/data/user/0/`).
    #[test]
    fn the_tree_keeps_files() {
        let e = alloc::vec![Entry { name: String::from("a.txt"), thing: [7; 32], dir: false }, Entry { name: String::from("sub"), thing: [9; 32], dir: true }];
        assert_eq!(decode_dir(&encode_dir(&e).unwrap()).unwrap(), e);
        assert_eq!(decode_dir(&encode_dir(&[]).unwrap()).unwrap(), Vec::new());
        assert_eq!(decode_file(&encode_file(b"hello").unwrap()).unwrap(), b"hello");
        let base = data_dir();
        let at = |p: &str| alloc::format!("{base}/{p}");
        assert_eq!(find(&at("files")), Found::Node { parent: None, id: root_id("files"), dir: true, name: String::from("files") });
        assert!(matches!(find(&at("no_backup/x")), Found::Absent { .. }));
        assert_eq!(find("/etc/passwd"), Found::Nowhere);
        // A directory and a file in it.
        assert!(mkdir_path(&at("files/notes")));
        let Found::Absent { parent, name } = find(&at("files/notes/n.txt")) else { panic!("the directory is there") };
        let id = make(&parent, &name, false).unwrap();
        assert!(write_file(&id, b"keep"));
        let Found::Node { id: found, dir: false, .. } = find(&at("files/notes/n.txt")) else { panic!("the file is there") };
        assert_eq!(read_file(&found), b"keep");
        // A deeper path under a missing directory is nowhere; a path with .. walks back.
        assert_eq!(find(&at("files/none/n.txt")), Found::Nowhere);
        assert!(matches!(find(&at("files/notes/../notes/n.txt")), Found::Node { dir: false, .. }));
        // Unlinked, it is gone and its value with it.
        assert!(unlink(&parent, "n.txt"));
        assert!(matches!(find(&at("files/notes/n.txt")), Found::Absent { .. }));
        assert!(get(&found).is_none());
        assert_eq!(normal("a//b/"), "a/b");
        assert_eq!(canonical("/x/./y/../z"), "/x/z");
    }
}
