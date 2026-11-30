//! android.net's Uri, its Builder, android.content's UriMatcher and ContentUris (docs/APK.md "Uris"): a Uri is its text, kept as Android's StringUri keeps it, and each part read from it as Android's parser reads it (the scheme before the first `:` that precedes any `/`, `?` or `#`; `//` then the authority to the next `/`, `?` or `#`; the path; `?` the query; `#` the fragment); the decoded forms percent-decoded as UTF-8, `+` left as it is (Android's `Uri.decode`).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// A Uri's area: word 0 its text (a string).
const TEXT: usize = 0;
/// The words of a Uri's area that hold references, for the collector.
pub const URI_REFS: u8 = 1 << TEXT;
/// A Builder's area: its scheme, authority, path, query and fragment, each encoded text or null.
const B_SCHEME: usize = 0;
const B_AUTHORITY: usize = 1;
const B_PATH: usize = 2;
const B_QUERY: usize = 3;
const B_FRAGMENT: usize = 4;
/// The words of a Builder's area that hold references, for the collector.
pub const BUILDER_REFS: u8 = 0b1_1111;

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}

/// A Uri's text split into its parts (each the encoded text as it stands, None where absent).
#[derive(Debug, Default, PartialEq)]
pub struct Parts {
    pub scheme: Option<String>,
    pub ssp: String,
    pub authority: Option<String>,
    pub path: Option<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
    pub hierarchical: bool,
}
pub fn parts(t: &str) -> Parts {
    let mut p = Parts::default();
    let (body, fragment) = match t.find('#') {
        Some(k) => (&t[..k], Some(String::from(&t[k + 1..]))),
        None => (t, None),
    };
    p.fragment = fragment;
    let colon = body.find(':').filter(|&k| !body[..k].contains(['/', '?']));
    let rest = match colon {
        Some(k) => {
            p.scheme = Some(String::from(&body[..k]));
            &body[k + 1..]
        }
        None => body,
    };
    p.ssp = String::from(rest);
    // Opaque: a scheme whose part after it does not start with `/` (mailto:x). Relative (no scheme) is hierarchical.
    p.hierarchical = p.scheme.is_none() || rest.starts_with('/');
    if !p.hierarchical {
        return p;
    }
    let (hier, query) = match rest.find('?') {
        Some(k) => (&rest[..k], Some(String::from(&rest[k + 1..]))),
        None => (rest, None),
    };
    p.query = query;
    if let Some(after) = hier.strip_prefix("//") {
        let end = after.find('/').unwrap_or(after.len());
        p.authority = Some(String::from(&after[..end]));
        p.path = Some(String::from(&after[end..]));
    } else {
        p.path = Some(String::from(hier));
    }
    p
}

/// Percent-decoding as UTF-8 (malformed sequences as U+FFFD), `+` kept.
pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut k = 0;
    while k < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[k] == b'%' && k + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[k + 1]), hex(b[k + 2])) {
                out.push((h * 16 + l) as u8);
                k += 3;
                continue;
            }
        }
        out.push(b[k]);
        k += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// Percent-encoding as Android's `Uri.encode`: every byte of the UTF-8 but the unreserved (`A-Z a-z 0-9 _ - ! . ~ ' ( ) *`) and those in `allow`.
pub fn encode(s: &str, allow: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &c in s.as_bytes() {
        let keep = c.is_ascii_alphanumeric() || b"_-!.~'()*".contains(&c) || (c < 0x80 && allow.as_bytes().contains(&c));
        if keep {
            out.push(c as char);
        } else {
            out.push_str(&alloc::format!("%{c:02X}"));
        }
    }
    out
}

fn new_uri(text: &str) -> i64 {
    let u = object::new(object::id(abi::URI));
    unsafe { set_word(u, TEXT, jstring::from_str(text)) };
    u
}
unsafe fn text(u: i64) -> String {
    unsafe { jstring::to_rust(word(u, TEXT)) }
}
fn opt(s: Option<String>) -> Ret {
    Ret::of(s.map_or(0, |x| jstring::from_str(&x)))
}

/// `Uri.parse(Ljava/lang/String;)…`, `Uri.EMPTY`, `toString()…`, `equals(…)Z`, `hashCode()I`, `compareTo(…)I` (by text, as Android's).
pub unsafe fn parse(s: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    Ret::of(new_uri(&unsafe { jstring::to_rust(s) }))
}
pub fn empty() -> Ret {
    Ret::of(new_uri(""))
}
pub unsafe fn to_string(this: i64) -> Ret {
    Ret::of(unsafe { word(this, TEXT) })
}
pub unsafe fn equals(this: i64, other: i64) -> Ret {
    if other == 0 || !object::extends(unsafe { object::class_of(other) }, object::id(abi::URI)) {
        return Ret::of(0);
    }
    Ret::of((unsafe { text(this) == text(other) }) as i64)
}
pub unsafe fn hash_code(this: i64) -> Ret {
    unsafe { jstring::hash_code(word(this, TEXT)) }
}
pub unsafe fn compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    unsafe { jstring::compare_to(word(this, TEXT), word(other, TEXT)) }
}
/// The parts' readers: `getScheme()`, `getSchemeSpecificPart()` (decoded), `getAuthority()`, `getHost()` (the authority without user and port), `getPath()`, `getEncodedPath()`, `getQuery()`, `getEncodedQuery()`, `getFragment()`, `getEncodedFragment()`, `isHierarchical()Z`.
pub unsafe fn get_scheme(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).scheme)
}
pub unsafe fn get_ssp(this: i64) -> Ret {
    Ret::of(jstring::from_str(&decode(&parts(&unsafe { text(this) }).ssp)))
}
pub unsafe fn get_authority(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).authority.map(|a| decode(&a)))
}
pub unsafe fn get_host(this: i64) -> Ret {
    let a = parts(&unsafe { text(this) }).authority;
    opt(a.map(|a| {
        let after_user = a.rsplit_once('@').map_or(a.as_str(), |(_, h)| h);
        // An IPv6 host is in brackets; any other ends at the port's `:`.
        let host = if after_user.starts_with('[') { after_user.trim_start_matches('[').split(']').next().unwrap_or("") } else { after_user.split(':').next().unwrap_or("") };
        decode(host)
    }))
}
pub unsafe fn get_path(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).path.map(|p| decode(&p)))
}
pub unsafe fn get_encoded_path(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).path)
}
pub unsafe fn get_query(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).query.map(|q| decode(&q)))
}
pub unsafe fn get_encoded_query(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).query)
}
pub unsafe fn get_fragment(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).fragment.map(|f| decode(&f)))
}
pub unsafe fn get_encoded_fragment(this: i64) -> Ret {
    opt(parts(&unsafe { text(this) }).fragment)
}
pub unsafe fn is_hierarchical(this: i64) -> Ret {
    Ret::of(parts(&unsafe { text(this) }).hierarchical as i64)
}
/// The path's segments, decoded (empty ones dropped, as Android's).
fn segments(path: &str) -> Vec<String> {
    path.split('/').filter(|s| !s.is_empty()).map(decode).collect()
}
/// `getPathSegments()Ljava/util/List;`, `getLastPathSegment()…`.
pub unsafe fn get_path_segments(this: i64) -> Ret {
    let segs = segments(&parts(&unsafe { text(this) }).path.unwrap_or_default());
    let l = object::new(object::id(abi::ARRAY_LIST));
    unsafe { crate::lang::array_list_init(l) };
    for s in segs {
        unsafe { crate::lang::array_list_add(l, jstring::from_str(&s)) };
    }
    Ret::of(l)
}
pub unsafe fn get_last_path_segment(this: i64) -> Ret {
    opt(segments(&parts(&unsafe { text(this) }).path.unwrap_or_default()).pop())
}
/// The query's pairs, each name and value decoded (`+` as a space in the value, Android's `getQueryParameter`).
fn query_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| {
        let (n, v) = p.split_once('=').unwrap_or((p, ""));
        (decode(n), decode(&v.replace('+', " ")))
    }).collect()
}
/// `getQueryParameter(Ljava/lang/String;)…` (the first's value), `getQueryParameters(…)Ljava/util/List;`, `getQueryParameterNames()Ljava/util/Set;`, `getBooleanQueryParameter(…Z)Z` (false for "false" or "0", Android's).
pub unsafe fn get_query_parameter(this: i64, name: i64) -> Ret {
    if name == 0 {
        return npe();
    }
    let p = parts(&unsafe { text(this) });
    if !p.hierarchical {
        return Ret::throw(object::throw_named("java.lang.UnsupportedOperationException", jstring::from_str("This isn't a hierarchical URI.")));
    }
    let n = unsafe { jstring::to_rust(name) };
    opt(p.query.and_then(|q| query_pairs(&q).into_iter().find(|(k, _)| *k == n).map(|(_, v)| v)))
}
pub unsafe fn get_query_parameters(this: i64, name: i64) -> Ret {
    if name == 0 {
        return npe();
    }
    let n = unsafe { jstring::to_rust(name) };
    let l = object::new(object::id(abi::ARRAY_LIST));
    unsafe { crate::lang::array_list_init(l) };
    for (_, v) in parts(&unsafe { text(this) }).query.map(|q| query_pairs(&q)).unwrap_or_default().into_iter().filter(|(k, _)| *k == n) {
        unsafe { crate::lang::array_list_add(l, jstring::from_str(&v)) };
    }
    Ret::of(l)
}
pub unsafe fn get_query_parameter_names(this: i64) -> Ret {
    let s = crate::collections::empty_set().value;
    for (k, _) in parts(&unsafe { text(this) }).query.map(|q| query_pairs(&q)).unwrap_or_default() {
        let r = unsafe { crate::collections::set_add(s, jstring::from_str(&k)) };
        if r.thrown != 0 {
            return r;
        }
    }
    Ret::of(s)
}
pub unsafe fn get_boolean_query_parameter(this: i64, name: i64, default: i64) -> Ret {
    let v = unsafe { get_query_parameter(this, name) };
    if v.thrown != 0 || v.value == 0 {
        return if v.thrown != 0 { v } else { Ret::of(default) };
    }
    let t = unsafe { jstring::to_rust(v.value) }.to_ascii_lowercase();
    Ret::of(!(t == "false" || t == "0") as i64)
}
/// `Uri.encode(Ljava/lang/String;)…`, `encode(…Ljava/lang/String;)…`, `decode(…)…`.
pub unsafe fn encode_string(s: i64) -> Ret {
    unsafe { encode_allow(s, 0) }
}
pub unsafe fn encode_allow(s: i64, allow: i64) -> Ret {
    if s == 0 {
        return Ret::of(0);
    }
    let a = if allow == 0 { String::new() } else { unsafe { jstring::to_rust(allow) } };
    Ret::of(jstring::from_str(&encode(&unsafe { jstring::to_rust(s) }, &a)))
}
pub unsafe fn decode_string(s: i64) -> Ret {
    if s == 0 {
        return Ret::of(0);
    }
    Ret::of(jstring::from_str(&decode(&unsafe { jstring::to_rust(s) })))
}
/// `Uri.fromFile(Ljava/io/File;)…` (`file://` and its absolute path), `fromParts(…)…` (scheme, the scheme-specific part encoded, the fragment), `withAppendedPath(…)…` (an encoded segment after the path).
pub unsafe fn from_file(f: i64) -> Ret {
    if f == 0 {
        return npe();
    }
    let p = unsafe { jstring::to_rust(crate::jfile::get_absolute_path(f).value) };
    Ret::of(new_uri(&alloc::format!("file://{}", encode(&p, "/"))))
}
pub unsafe fn from_parts(scheme: i64, ssp: i64, fragment: i64) -> Ret {
    if scheme == 0 || ssp == 0 {
        return npe();
    }
    let mut t = alloc::format!("{}:{}", unsafe { jstring::to_rust(scheme) }, encode(&unsafe { jstring::to_rust(ssp) }, ""));
    if fragment != 0 {
        t.push('#');
        t.push_str(&encode(&unsafe { jstring::to_rust(fragment) }, ""));
    }
    Ret::of(new_uri(&t))
}
pub unsafe fn with_appended_path(base: i64, seg: i64) -> Ret {
    if base == 0 {
        return npe();
    }
    let b = unsafe { builder_of(base) };
    if seg != 0 {
        unsafe { append_encoded(b, &encode(&jstring::to_rust(seg), "")) };
    }
    unsafe { build(b) }
}

// ---- Uri.Builder ----

/// `Uri$Builder.<init>()V`, `Uri.buildUpon()…`.
pub fn builder_init(_this: i64) -> i64 {
    0
}
unsafe fn builder_of(u: i64) -> i64 {
    let p = parts(&unsafe { text(u) });
    let b = object::new(object::id(abi::URI_BUILDER));
    let put = |k: usize, v: Option<String>| unsafe { set_word(b, k, v.map_or(0, |x| jstring::from_str(&x))) };
    put(B_SCHEME, p.scheme);
    put(B_AUTHORITY, p.authority);
    put(B_PATH, p.path);
    put(B_QUERY, p.query);
    put(B_FRAGMENT, p.fragment);
    b
}
pub unsafe fn build_upon(this: i64) -> Ret {
    Ret::of(unsafe { builder_of(this) })
}
unsafe fn field(b: i64, k: usize) -> Option<String> {
    let w = unsafe { word(b, k) };
    if w == 0 { None } else { Some(unsafe { jstring::to_rust(w) }) }
}
unsafe fn set_field(b: i64, k: usize, v: Option<&str>) -> Ret {
    unsafe { set_word(b, k, v.map_or(0, jstring::from_str)) };
    Ret::of(b)
}
/// The Builder's setters: `scheme(…)`, `authority(…)` (encoded here), `encodedAuthority(…)`, `path(…)` (encoded, `/` kept), `encodedPath(…)`, `appendPath(…)` (one encoded segment), `appendEncodedPath(…)`, `query(…)`, `encodedQuery(…)`, `appendQueryParameter(…)`, `clearQuery()`, `fragment(…)`, `encodedFragment(…)`; each returns the builder.
unsafe fn arg(s: i64) -> Option<String> {
    if s == 0 { None } else { Some(unsafe { jstring::to_rust(s) }) }
}
pub unsafe fn b_scheme(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_SCHEME, arg(s).as_deref()) }
}
pub unsafe fn b_authority(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_AUTHORITY, arg(s).map(|a| encode(&a, "@:[]")).as_deref()) }
}
pub unsafe fn b_encoded_authority(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_AUTHORITY, arg(s).as_deref()) }
}
pub unsafe fn b_path(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_PATH, arg(s).map(|p| encode(&p, "/")).as_deref()) }
}
pub unsafe fn b_encoded_path(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_PATH, arg(s).as_deref()) }
}
unsafe fn append_encoded(b: i64, seg: &str) {
    let mut p = unsafe { field(b, B_PATH) }.unwrap_or_default();
    if !p.ends_with('/') {
        p.push('/');
    }
    p.push_str(seg.trim_start_matches('/'));
    unsafe { set_word(b, B_PATH, jstring::from_str(&p)) };
}
pub unsafe fn b_append_path(this: i64, s: i64) -> Ret {
    if let Some(seg) = unsafe { arg(s) } {
        unsafe { append_encoded(this, &encode(&seg, "")) };
    }
    Ret::of(this)
}
pub unsafe fn b_append_encoded_path(this: i64, s: i64) -> Ret {
    if let Some(seg) = unsafe { arg(s) } {
        unsafe { append_encoded(this, &seg) };
    }
    Ret::of(this)
}
pub unsafe fn b_query(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_QUERY, arg(s).map(|q| encode(&q, "=&")).as_deref()) }
}
pub unsafe fn b_encoded_query(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_QUERY, arg(s).as_deref()) }
}
pub unsafe fn b_append_query_parameter(this: i64, k: i64, v: i64) -> Ret {
    let pair = alloc::format!("{}={}", encode(&unsafe { arg(k) }.unwrap_or_default(), ""), encode(&unsafe { arg(v) }.unwrap_or_default(), ""));
    let q = match unsafe { field(this, B_QUERY) } {
        Some(q) if !q.is_empty() => alloc::format!("{q}&{pair}"),
        _ => pair,
    };
    unsafe { set_field(this, B_QUERY, Some(&q)) }
}
pub unsafe fn b_clear_query(this: i64) -> Ret {
    unsafe { set_field(this, B_QUERY, None) }
}
pub unsafe fn b_fragment(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_FRAGMENT, arg(s).map(|f| encode(&f, "")).as_deref()) }
}
pub unsafe fn b_encoded_fragment(this: i64, s: i64) -> Ret {
    unsafe { set_field(this, B_FRAGMENT, arg(s).as_deref()) }
}
/// `Uri$Builder.build()…`, `toString()…`: the parts joined as Android's builder joins them (a path given an authority starts with `/`).
fn joined(b: i64) -> String {
    let (scheme, authority, path, query, fragment) = unsafe { (field(b, B_SCHEME), field(b, B_AUTHORITY), field(b, B_PATH), field(b, B_QUERY), field(b, B_FRAGMENT)) };
    let mut t = String::new();
    if let Some(s) = scheme {
        t.push_str(&s);
        t.push(':');
    }
    if let Some(a) = &authority {
        t.push_str("//");
        t.push_str(a);
    }
    if let Some(p) = path {
        if authority.is_some() && !p.is_empty() && !p.starts_with('/') {
            t.push('/');
        }
        t.push_str(&p);
    }
    if let Some(q) = query {
        t.push('?');
        t.push_str(&q);
    }
    if let Some(f) = fragment {
        t.push('#');
        t.push_str(&f);
    }
    t
}
pub unsafe fn build(this: i64) -> Ret {
    Ret::of(new_uri(&joined(this)))
}
pub unsafe fn b_to_string(this: i64) -> Ret {
    Ret::of(jstring::from_str(&joined(this)))
}

// ---- ContentUris ----

/// `ContentUris.withAppendedId(Landroid/net/Uri;J)…`, `parseId(Landroid/net/Uri;)J` (the last segment's number; NumberFormatException for one that is none, -1 for no segment: Android's).
pub unsafe fn with_appended_id(u: i64, id: i64) -> Ret {
    if u == 0 {
        return npe();
    }
    let b = unsafe { builder_of(u) };
    unsafe { append_encoded(b, &alloc::format!("{id}")) };
    unsafe { build(b) }
}
pub unsafe fn parse_id(u: i64) -> Ret {
    if u == 0 {
        return npe();
    }
    match segments(&parts(&unsafe { text(u) }).path.unwrap_or_default()).pop() {
        None => Ret::of(-1),
        Some(s) => match s.parse::<i64>() {
            Ok(n) => Ret::of(n),
            Err(_) => Ret::throw(object::throw_named("java.lang.NumberFormatException", jstring::from_str(&s))),
        },
    }
}

// ---- UriMatcher ----

/// A matcher's area: word 0 its rules (a Rust box, freed with it: (authority, path segments, code)), word 1 the code for no match.
const M_RULES: usize = 0;
const M_ROOT: usize = 1;
type Rules = Vec<(String, Vec<String>, i64)>;
unsafe fn rules<'a>(m: i64) -> &'a mut Rules {
    let p = unsafe { word(m, M_RULES) } as *mut Rules;
    if p.is_null() {
        let b = Box::into_raw(Box::new(Rules::new()));
        unsafe { set_word(m, M_RULES, b as i64) };
        return unsafe { &mut *b };
    }
    unsafe { &mut *p }
}
/// A matcher's rules freed (the collector, when it dies).
pub unsafe fn free_matcher(m: i64) {
    let p = unsafe { word(m, M_RULES) } as *mut Rules;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(m, M_RULES, 0) };
    }
}
/// `UriMatcher.<init>(I)V`, `addURI(Ljava/lang/String;Ljava/lang/String;I)V` (a path's `*` any segment, `#` a number), `match(Landroid/net/Uri;)I` (the first rule that fits, in the order added; Android's tree takes exact segments before wildcards, which this order gives for every matcher whose rules are added specific first, as Android's own providers add them).
pub unsafe fn matcher_init(this: i64, code: i64) -> i64 {
    unsafe {
        set_word(this, M_RULES, 0);
        set_word(this, M_ROOT, code);
        rules(this);
    }
    0
}
pub unsafe fn add_uri(this: i64, authority: i64, path: i64, code: i64) -> i64 {
    let a = unsafe { arg(authority) }.unwrap_or_default();
    let p = unsafe { arg(path) }.unwrap_or_default();
    let segs: Vec<String> = p.split('/').filter(|s| !s.is_empty()).map(String::from).collect();
    unsafe { rules(this) }.push((a, segs, code));
    0
}
pub unsafe fn match_uri(this: i64, u: i64) -> Ret {
    if u == 0 {
        return npe();
    }
    let p = parts(&unsafe { text(u) });
    let auth = p.authority.unwrap_or_default();
    let segs = segments(&p.path.unwrap_or_default());
    let fits = |rule: &[String]| rule.len() == segs.len() && rule.iter().zip(segs.iter()).all(|(r, s)| r == "*" || (r == "#" && !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())) || r == s);
    // Exact segments first, then wildcards (Android's tree order), each in the order added.
    let rs = unsafe { rules(this) };
    let exact = rs.iter().find(|(a, r, _)| *a == auth && fits(r) && r.iter().all(|x| x != "*" && x != "#"));
    let any = rs.iter().find(|(a, r, _)| (*a == auth || a == "*") && fits(r));
    Ret::of(exact.or(any).map_or(unsafe { word(this, M_ROOT) }, |(_, _, c)| *c))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Android's parse of the common forms, decoding, encoding and the builder's join.
    #[test]
    fn uris_part_as_android_parts_them() {
        let p = parts("content://com.google.android.keep/notes/12?x=a%20b&y=c+d#frag");
        assert_eq!(p.scheme.as_deref(), Some("content"));
        assert_eq!(p.authority.as_deref(), Some("com.google.android.keep"));
        assert_eq!(p.path.as_deref(), Some("/notes/12"));
        assert_eq!(p.query.as_deref(), Some("x=a%20b&y=c+d"));
        assert_eq!(p.fragment.as_deref(), Some("frag"));
        assert_eq!(query_pairs(p.query.as_deref().unwrap()), [(String::from("x"), String::from("a b")), (String::from("y"), String::from("c d"))]);
        let m = parts("mailto:someone@example.com");
        assert!(!m.hierarchical);
        assert_eq!(m.path, None);
        assert_eq!(decode("a%2Fb%E2%82%AC+"), "a/b\u{20ac}+");
        assert_eq!(encode("a b/\u{e9}", ""), "a%20b%2F%C3%A9");
        assert_eq!(encode("a b/c", "/"), "a%20b/c");
        assert_eq!(segments("/notes//12/"), ["notes", "12"]);
    }
}
