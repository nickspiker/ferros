//! java.lang's strings: `String` as toka lays a string out (the String class id, its length in UTF-16 units, the units), made by the library where a member answers one, and `StringBuilder` over a Rust `Vec<u16>` (its area's word 0, freed with it).
//! Every text is UTF-16 code units, Java's own form; a Rust string the library makes one from is encoded so.

use crate::object::{self, set_word, word};
use crate::{Ret, abi};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// A string's units.
///
/// # Safety
/// `s` is a string object (toka's constant, or one this library made).
pub unsafe fn units<'a>(s: i64) -> &'a [u16] {
    unsafe {
        let n = (s as *const u64).add(1).read() as usize;
        core::slice::from_raw_parts((s as *const u8).add(16) as *const u16, n)
    }
}

/// A new string of these units.
pub fn new(units: &[u16]) -> i64 {
    let s = object::alloc(16 + 2 * units.len());
    unsafe {
        (s as *mut u64).write(u64::from(abi::STRING));
        (s as *mut u64).add(1).write(units.len() as u64);
        core::ptr::copy_nonoverlapping(units.as_ptr(), (s as *mut u8).add(16) as *mut u16, units.len());
    }
    s
}

/// A new string of a Rust string's text.
pub fn from_str(text: &str) -> i64 {
    let u: Vec<u16> = text.encode_utf16().collect();
    new(&u)
}

/// A string's text as Rust's (a lone surrogate as U+FFFD), for the console.
///
/// # Safety
/// As `units`.
pub unsafe fn to_rust(s: i64) -> String {
    char::decode_utf16(unsafe { units(s) }.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// The NullPointerException a member throws for a null string argument.
fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}

/// The StringIndexOutOfBoundsException (an IndexOutOfBoundsException) a member throws for an index outside its string.
fn out_of_bounds() -> Ret {
    Ret::throw(object::throw_named("java.lang.StringIndexOutOfBoundsException", 0))
}

/// `String.length()I`.
pub unsafe fn length(this: i64) -> Ret {
    Ret::of(unsafe { units(this) }.len() as i64)
}

/// `String.isEmpty()Z`.
pub unsafe fn is_empty(this: i64) -> Ret {
    Ret::of(unsafe { units(this) }.is_empty() as i64)
}

/// `String.charAt(I)C`.
/// WHY the bounds test: the index is the app's, and Java throws for one outside the string.
pub unsafe fn char_at(this: i64, k: i64) -> Ret {
    let u = unsafe { units(this) };
    match usize::try_from(k).ok().and_then(|k| u.get(k)) {
        Some(&c) => Ret::of(i64::from(c)),
        None => out_of_bounds(),
    }
}

/// Whether `obj` is a string (its class id is String's).
unsafe fn is_string(obj: i64) -> bool {
    obj != 0 && unsafe { object::class_of(obj) } == abi::STRING
}

/// `String.equals(Ljava/lang/Object;)Z`: the same units, and the other a string.
pub unsafe fn equals(this: i64, other: i64) -> Ret {
    Ret::of(unsafe { is_string(other) && units(this) == units(other) } as i64)
}

/// `String.equalsIgnoreCase(Ljava/lang/String;)Z`: unit by unit, equal after Java's upper then lower case of each (here each unit's own case mapping where it maps to one unit).
pub unsafe fn equals_ignore_case(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::of(0);
    }
    let (a, b) = unsafe { (units(this), units(other)) };
    Ret::of((a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| x == y || fold(x) == fold(y))) as i64)
}

/// One unit's case folded as Java's equalsIgnoreCase does it (to upper, then to lower), where the mapping keeps it one unit.
fn fold(u: u16) -> u16 {
    let up = map_unit(u, true);
    map_unit(up, false)
}

/// One unit to upper or lower case where Rust's mapping of it is one character of one unit; else as it stands.
fn map_unit(u: u16, upper: bool) -> u16 {
    let Some(c) = char::from_u32(u32::from(u)) else { return u };
    let mut m = if upper { c.to_uppercase().collect::<Vec<char>>() } else { c.to_lowercase().collect::<Vec<char>>() };
    match (m.len(), m.pop()) {
        (1, Some(x)) if (x as u32) < (1 << 16) => x as u16,
        _ => u,
    }
}

/// `String.hashCode()I`: Java's s[0]·31^(n−1) + … + s[n−1], in wrapping int arithmetic (the hash is defined so).
pub unsafe fn hash_code(this: i64) -> Ret {
    let h = unsafe { units(this) }.iter().fold(0i32, |h, &c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
    Ret::of(i64::from(h))
}

/// `String.indexOf(I)I`: the first unit equal to the code point (a supplementary one as its surrogate pair), or -1.
pub unsafe fn index_of_char(this: i64, ch: i64) -> Ret {
    unsafe { index_of_char_from(this, ch, 0) }
}

/// `String.indexOf(II)I`: from `from` (below 0 as 0, past the end none).
pub unsafe fn index_of_char_from(this: i64, ch: i64, from: i64) -> Ret {
    let u = unsafe { units(this) };
    let from = from.max(0) as usize;
    let mut buf = [0u16; 2];
    let needle: &[u16] = match char::from_u32(ch as u32) {
        Some(c) => c.encode_utf16(&mut buf),
        None => {
            buf[0] = ch as u16;
            &buf[..1]
        }
    };
    Ret::of(find(u, needle, from).map_or(-1, |k| k as i64))
}

/// The first place at or after `from` where `needle` starts in `hay`.
fn find(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= hay.len()).then_some(from);
    }
    (from..hay.len().checked_sub(needle.len() - 1)?).find(|&k| hay[k..k + needle.len()] == *needle)
}

/// `String.indexOf(Ljava/lang/String;)I`.
pub unsafe fn index_of(this: i64, s: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    Ret::of(unsafe { find(units(this), units(s), 0) }.map_or(-1, |k| k as i64))
}

/// `String.lastIndexOf(I)I`.
pub unsafe fn last_index_of_char(this: i64, ch: i64) -> Ret {
    Ret::of(unsafe { units(this) }.iter().rposition(|&c| i64::from(c) == ch).map_or(-1, |k| k as i64))
}

/// `String.contains(Ljava/lang/CharSequence;)Z` for a string argument (the CharSequence the app passes is a string or a builder).
pub unsafe fn contains(this: i64, s: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    let other = unsafe { sequence(s) };
    Ret::of(unsafe { find(units(this), &other, 0) }.is_some() as i64)
}

/// A CharSequence's units: a string's, or a StringBuilder's.
unsafe fn sequence(s: i64) -> Vec<u16> {
    if unsafe { is_string(s) } {
        unsafe { units(s) }.to_vec()
    } else {
        unsafe { builder(s) }.clone()
    }
}

/// `String.substring(I)Ljava/lang/String;`.
pub unsafe fn substring(this: i64, from: i64) -> Ret {
    let n = unsafe { units(this) }.len() as i64;
    unsafe { substring_to(this, from, n) }
}

/// `String.substring(II)Ljava/lang/String;`.
/// WHY the range test: both ends are the app's ints, and Java throws for a range outside the string or reversed.
pub unsafe fn substring_to(this: i64, from: i64, to: i64) -> Ret {
    let u = unsafe { units(this) };
    if from < 0 || to < from || to as usize > u.len() {
        return out_of_bounds();
    }
    if from == 0 && to as usize == u.len() {
        return Ret::of(this);
    }
    Ret::of(new(&u[from as usize..to as usize]))
}

/// `String.startsWith(Ljava/lang/String;)Z`.
pub unsafe fn starts_with(this: i64, prefix: i64) -> Ret {
    if prefix == 0 {
        return npe();
    }
    Ret::of(unsafe { units(this).starts_with(units(prefix)) } as i64)
}

/// `String.startsWith(Ljava/lang/String;I)Z`.
pub unsafe fn starts_with_at(this: i64, prefix: i64, at: i64) -> Ret {
    if prefix == 0 {
        return npe();
    }
    let u = unsafe { units(this) };
    Ret::of((at >= 0 && (at as usize) <= u.len() && u[at as usize..].starts_with(unsafe { units(prefix) })) as i64)
}

/// `String.endsWith(Ljava/lang/String;)Z`.
pub unsafe fn ends_with(this: i64, suffix: i64) -> Ret {
    if suffix == 0 {
        return npe();
    }
    Ret::of(unsafe { units(this).ends_with(units(suffix)) } as i64)
}

/// `String.replace(CC)Ljava/lang/String;`.
pub unsafe fn replace_char(this: i64, from: i64, to: i64) -> Ret {
    let u = unsafe { units(this) };
    if !u.iter().any(|&c| i64::from(c) == from) {
        return Ret::of(this);
    }
    let v: Vec<u16> = u.iter().map(|&c| if i64::from(c) == from { to as u16 } else { c }).collect();
    Ret::of(new(&v))
}

/// `String.concat(Ljava/lang/String;)Ljava/lang/String;`.
pub unsafe fn concat(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    let mut v = unsafe { units(this) }.to_vec();
    v.extend_from_slice(unsafe { units(other) });
    Ret::of(new(&v))
}

/// `String.toString()Ljava/lang/String;`: itself.
pub fn to_string(this: i64) -> Ret {
    Ret::of(this)
}

/// `String.toLowerCase()Ljava/lang/String;` and `toUpperCase()`: each unit mapped where its mapping is one unit (Java's full mappings that change a string's length are not kept yet).
pub unsafe fn to_lower_case(this: i64) -> Ret {
    let v: Vec<u16> = unsafe { units(this) }.iter().map(|&c| map_unit(c, false)).collect();
    Ret::of(new(&v))
}
pub unsafe fn to_upper_case(this: i64) -> Ret {
    let v: Vec<u16> = unsafe { units(this) }.iter().map(|&c| map_unit(c, true)).collect();
    Ret::of(new(&v))
}

/// `String.trim()Ljava/lang/String;`: every unit at or below a space taken off both ends, as Java's trim.
pub unsafe fn trim(this: i64) -> Ret {
    let u = unsafe { units(this) };
    let a = u.iter().position(|&c| c > 32).unwrap_or(u.len());
    let b = u.iter().rposition(|&c| c > 32).map_or(a, |k| k + 1);
    if a == 0 && b == u.len() {
        return Ret::of(this);
    }
    Ret::of(new(&u[a..b]))
}

/// `String.compareTo(Ljava/lang/String;)I`: the first differing unit's difference, else the lengths'.
pub unsafe fn compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    let (a, b) = unsafe { (units(this), units(other)) };
    for (x, y) in a.iter().zip(b) {
        if x != y {
            return Ret::of(i64::from(*x) - i64::from(*y));
        }
    }
    Ret::of(a.len() as i64 - b.len() as i64)
}

/// `String.intern()Ljava/lang/String;`: the one string of these units the library keeps (the first it was given), so two interned strings of the same text are the same object, as Java's.
pub unsafe fn intern(this: i64) -> Ret {
    let u = unsafe { units(this) };
    let pool = unsafe { &mut *core::ptr::addr_of_mut!(INTERNED) };
    for &s in pool.iter() {
        if unsafe { units(s) } == u {
            return Ret::of(s);
        }
    }
    // The pool's strings are roots: an interned string lives as long as the app (Java's own pool is a root too).
    #[cfg(not(test))]
    crate::gc::global().root(this);
    pool.push(this);
    Ret::of(this)
}

/// The interned strings (linear: an app interns a handful).
static mut INTERNED: Vec<i64> = Vec::new();

/// `String.valueOf(I)Ljava/lang/String;` and `Integer.toString(I)`.
pub fn value_of_int(v: i64) -> Ret {
    Ret::of(from_str(&alloc::format!("{}", v as i32)))
}
/// `String.valueOf(J)Ljava/lang/String;` and `Long.toString(J)`.
pub fn value_of_long(v: i64) -> Ret {
    Ret::of(from_str(&alloc::format!("{v}")))
}
/// `String.valueOf(Z)Ljava/lang/String;`.
pub fn value_of_bool(v: i64) -> Ret {
    Ret::of(from_str(if v != 0 { "true" } else { "false" }))
}
/// `String.valueOf(C)Ljava/lang/String;`.
pub fn value_of_char(v: i64) -> Ret {
    Ret::of(new(&[v as u16]))
}

/// `String.valueOf(Ljava/lang/Object;)Ljava/lang/String;`: "null" for null, else the object's `toString()` (its class's override, or Object's own).
pub unsafe fn value_of_object(obj: i64) -> Ret {
    if obj == 0 {
        return Ret::of(from_str("null"));
    }
    unsafe { crate::jlang::object_to_string(obj) }
}

/// `String.<init>()V` as toka compiles it (`java.lang.String.<init>()Ljava/lang/String;`, a factory): the empty string.
pub fn new_empty() -> Ret {
    Ret::of(new(&[]))
}

/// `String.<init>([C)V` as a factory: the array's chars.
pub unsafe fn new_from_chars(chars: i64) -> Ret {
    if chars == 0 {
        return npe();
    }
    let n = unsafe { word(chars, 0) } as usize;
    let u = unsafe { core::slice::from_raw_parts((chars as *const u8).add(16) as *const u16, n) };
    Ret::of(new(u))
}

/// `String.<init>([CII)V` as a factory: `count` chars from `offset`.
/// WHY the range test: the offset and count are the app's, and Java throws for a range outside the array.
pub unsafe fn new_from_chars_range(chars: i64, offset: i64, count: i64) -> Ret {
    if chars == 0 {
        return npe();
    }
    let n = unsafe { word(chars, 0) } as i64;
    if offset < 0 || count < 0 || offset + count > n {
        return out_of_bounds();
    }
    let u = unsafe { core::slice::from_raw_parts((chars as *const u8).add(16 + 2 * offset as usize) as *const u16, count as usize) };
    Ret::of(new(u))
}

/// `String.<init>([B)V` and `<init>([BLjava/nio/charset/Charset;)V` as factories: the bytes decoded as UTF-8 (Android's default charset, and the one apps pass), a malformed sequence as U+FFFD.
pub unsafe fn new_from_bytes(bytes: i64) -> Ret {
    if bytes == 0 {
        return npe();
    }
    let n = unsafe { word(bytes, 0) } as usize;
    let b = unsafe { core::slice::from_raw_parts((bytes as *const u8).add(16), n) };
    Ret::of(from_str(&String::from_utf8_lossy(b)))
}
pub unsafe fn new_from_bytes_charset(bytes: i64, _charset: i64) -> Ret {
    unsafe { new_from_bytes(bytes) }
}

/// `String.<init>(Ljava/lang/String;)V` as a factory: a new string of the same units.
pub unsafe fn new_from_string(s: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    Ret::of(new(unsafe { units(s) }))
}

/// `String.<init>(Ljava/lang/StringBuilder;)V` as a factory.
pub unsafe fn new_from_builder(b: i64) -> Ret {
    if b == 0 {
        return npe();
    }
    Ret::of(new(unsafe { builder(b) }))
}

/// `StringBuilder`'s area: word 0 its `Vec<u16>`.
const UNITS: usize = 0;

/// A builder's units.
///
/// # Safety
/// `b` is a StringBuilder its constructor ran on.
pub unsafe fn builder<'a>(b: i64) -> &'a mut Vec<u16> {
    unsafe { &mut *(word(b, UNITS) as *mut Vec<u16>) }
}

/// A builder's `Vec` freed with it (the collector's finaliser).
///
/// # Safety
/// `b` is a dead StringBuilder.
pub unsafe fn free_builder(b: i64) {
    let p = unsafe { word(b, UNITS) } as *mut Vec<u16>;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(b, UNITS, 0) };
    }
}

/// `StringBuilder.<init>()V`.
pub unsafe fn builder_init(this: i64) -> i64 {
    unsafe { set_word(this, UNITS, Box::into_raw(Box::new(Vec::<u16>::new())) as i64) };
    0
}
/// `StringBuilder.<init>(I)V`: its capacity a hint only.
pub unsafe fn builder_init_capacity(this: i64, _capacity: i64) -> i64 {
    unsafe { builder_init(this) }
}
/// `StringBuilder.<init>(Ljava/lang/String;)V`.
pub unsafe fn builder_init_string(this: i64, s: i64) -> i64 {
    if s == 0 {
        return object::throw(abi::NULL_POINTER);
    }
    unsafe {
        builder_init(this);
        builder(this).extend_from_slice(units(s));
    }
    0
}

/// `StringBuilder.append(Ljava/lang/String;)Ljava/lang/StringBuilder;`: "null" for null.
pub unsafe fn append_string(this: i64, s: i64) -> Ret {
    unsafe {
        if s == 0 {
            builder(this).extend("null".encode_utf16());
        } else {
            builder(this).extend_from_slice(units(s));
        }
    }
    Ret::of(this)
}
/// `StringBuilder.append(C)`.
pub unsafe fn append_char(this: i64, c: i64) -> Ret {
    unsafe { builder(this).push(c as u16) };
    Ret::of(this)
}
/// `StringBuilder.append(I)`.
pub unsafe fn append_int(this: i64, v: i64) -> Ret {
    unsafe { builder(this).extend(alloc::format!("{}", v as i32).encode_utf16()) };
    Ret::of(this)
}
/// `StringBuilder.append(J)`.
pub unsafe fn append_long(this: i64, v: i64) -> Ret {
    unsafe { builder(this).extend(alloc::format!("{v}").encode_utf16()) };
    Ret::of(this)
}
/// `StringBuilder.append(Z)`.
pub unsafe fn append_bool(this: i64, v: i64) -> Ret {
    unsafe { builder(this).extend((if v != 0 { "true" } else { "false" }).encode_utf16()) };
    Ret::of(this)
}
/// `StringBuilder.append(F)` and `append(D)`: Java's shortest decimal that reads back to the same value (Rust's float formatting is the same shortest round trip; Java writes an integral value with ".0", and uses its E notation outside 10^-3 to 10^7, which this keeps).
pub unsafe fn append_float(this: i64, v: f64) -> Ret {
    unsafe { builder(this).extend(java_double(f64::from(v as f32), true).encode_utf16()) };
    Ret::of(this)
}
pub unsafe fn append_double(this: i64, v: f64) -> Ret {
    unsafe { builder(this).extend(java_double(v, false).encode_utf16()) };
    Ret::of(this)
}

/// A float or double as Java's `toString` writes it.
pub fn java_double(v: f64, single: bool) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0. { "Infinity".into() } else { "-Infinity".into() };
    }
    if v == 0. {
        return if v.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let a = v.abs();
    if (1e-3..1e7).contains(&a) {
        let s = if single { alloc::format!("{}", v as f32) } else { alloc::format!("{v}") };
        if s.contains('.') { s } else { alloc::format!("{s}.0") }
    } else {
        // Java's computerized scientific notation: one digit before the point, "E", the exponent.
        let s = if single { alloc::format!("{:e}", v as f32) } else { alloc::format!("{v:e}") };
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = if m.contains('.') { String::from(m) } else { alloc::format!("{m}.0") };
        alloc::format!("{m}E{e}")
    }
}

/// `StringBuilder.append(Ljava/lang/Object;)`: `String.valueOf` of it.
pub unsafe fn append_object(this: i64, obj: i64) -> Ret {
    let r = unsafe { value_of_object(obj) };
    if r.thrown != 0 {
        return r;
    }
    unsafe { append_string(this, r.value) }
}
/// `StringBuilder.append(Ljava/lang/CharSequence;)`: a string's or a builder's units, "null" for null.
pub unsafe fn append_sequence(this: i64, s: i64) -> Ret {
    if s == 0 {
        return unsafe { append_string(this, 0) };
    }
    let u = unsafe { sequence(s) };
    unsafe { builder(this).extend_from_slice(&u) };
    Ret::of(this)
}
/// `StringBuilder.toString()Ljava/lang/String;`.
pub unsafe fn builder_to_string(this: i64) -> Ret {
    Ret::of(new(unsafe { builder(this) }))
}
/// `StringBuilder.length()I`.
pub unsafe fn builder_length(this: i64) -> Ret {
    Ret::of(unsafe { builder(this) }.len() as i64)
}
/// `StringBuilder.charAt(I)C`.
pub unsafe fn builder_char_at(this: i64, k: i64) -> Ret {
    match usize::try_from(k).ok().and_then(|k| unsafe { builder(this) }.get(k).copied()) {
        Some(c) => Ret::of(i64::from(c)),
        None => out_of_bounds(),
    }
}
/// `StringBuilder.setLength(I)V`: cut, or padded with U+0000, as Java's.
pub unsafe fn builder_set_length(this: i64, n: i64) -> i64 {
    if n < 0 {
        return out_of_bounds().thrown;
    }
    unsafe { builder(this).resize(n as usize, 0) };
    0
}

/// `String.indexOf(Ljava/lang/String;I)I`: from `from` (below 0 as 0).
pub unsafe fn index_of_from(this: i64, s: i64, from: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    Ret::of(unsafe { find(units(this), units(s), from.max(0) as usize) }.map_or(-1, |k| k as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> i64 {
        from_str(t)
    }
    fn text(r: Ret) -> String {
        unsafe { to_rust(r.value) }
    }

    /// Java's own answers for the members Keep reaches first.
    #[test]
    fn strings_answer_as_java_does() {
        unsafe {
            assert_eq!(hash_code(s("hello")).value, 99162322);
            assert_eq!(hash_code(s("")).value, 0);
            assert_eq!(index_of_char(s("a.b.c"), '.' as i64).value, 1);
            assert_eq!(index_of_char_from(s("a.b.c"), '.' as i64, 2).value, 3);
            assert_eq!(index_of(s("keep notes"), s("note")).value, 5);
            assert_eq!(index_of(s("keep"), s("")).value, 0);
            assert_eq!(index_of(s("keep"), s("x")).value, -1);
            assert_eq!(text(substring(s("com.google"), 4)), "google");
            assert_eq!(text(substring_to(s("com.google"), 0, 3)), "com");
            assert!(substring_to(s("abc"), 2, 1).thrown != 0);
            assert_eq!(starts_with(s("android.os"), s("android")).value, 1);
            assert_eq!(text(replace_char(s("a/b/c"), '/' as i64, '.' as i64)), "a.b.c");
            assert_eq!(text(trim(s("  x y \n"))), "x y");
            assert_eq!(compare_to(s("a"), s("b")).value, -1);
            assert_eq!(compare_to(s("ab"), s("a")).value, 1);
            assert_eq!(equals(s("x"), s("x")).value, 1);
            assert_eq!(equals_ignore_case(s("Keep"), s("kEEP")).value, 1);
            assert!(char_at(s("ab"), 2).thrown != 0);
        }
    }

    /// A builder appends as Java's StringBuilder: ints, longs, booleans, chars, and floats in Java's notation.
    #[test]
    fn a_builder_appends_as_java_does() {
        let b = object::new(0);
        unsafe {
            builder_init(b);
            append_string(b, s("n="));
            append_int(b, -7);
            append_char(b, ',' as i64);
            append_long(b, 1 << 40);
            append_bool(b, 1);
            append_string(b, 0);
            assert_eq!(text(builder_to_string(b)), "n=-7,1099511627776truenull");
            // A range of a sequence, of "null" for none, and the throw for a range outside it.
            append_sequence_range(b, s("abcdef"), 1, 3);
            append_sequence_range(b, 0, 0, 2);
            assert_eq!(text(builder_to_string(b)), "n=-7,1099511627776truenullbcnu");
            assert!(append_sequence_range(b, s("ab"), 1, 3).thrown != 0);
            assert!(append_sequence_range(b, s("ab"), 2, 1).thrown != 0);
            assert_eq!(text(to_lower_case_locale(s("KeEp"), 0)), "keep");
        }
        assert_eq!(java_double(1., false), "1.0");
        assert_eq!(java_double(0.5, false), "0.5");
        assert_eq!(java_double(1e7, false), "1.0E7");
        assert_eq!(java_double(1.5e-4, false), "1.5E-4");
        assert_eq!(java_double(f64::from(0.1f32), true), "0.1");
        assert_eq!(java_double(-0., false), "-0.0");
        assert_eq!(java_double(f64::NAN, false), "NaN");
    }
}

/// `StringBuilder.append(Ljava/lang/CharSequence;II)Ljava/lang/StringBuilder;`: units `start` to `end` of the sequence (of "null" for a null one, as Java's).
/// WHY the test: both ends are the app's; Java throws IndexOutOfBoundsException for a range outside the sequence, and the slice would panic there.
pub unsafe fn append_sequence_range(this: i64, s: i64, start: i64, end: i64) -> Ret {
    let u: Vec<u16> = if s == 0 { "null".encode_utf16().collect() } else { unsafe { sequence(s) } };
    if start < 0 || start > end || end > u.len() as i64 {
        return Ret::throw(object::throw_named("java.lang.IndexOutOfBoundsException", 0));
    }
    unsafe { builder(this).extend_from_slice(&u[start as usize..end as usize]) };
    Ret::of(this)
}
/// `String.toLowerCase(Ljava/util/Locale;)Ljava/lang/String;`, `toUpperCase(Ljava/util/Locale;)…`: the same mapping for every locale (the library's case map is the locale-free one).
pub unsafe fn to_lower_case_locale(this: i64, _locale: i64) -> Ret {
    unsafe { to_lower_case(this) }
}
pub unsafe fn to_upper_case_locale(this: i64, _locale: i64) -> Ret {
    unsafe { to_upper_case(this) }
}
