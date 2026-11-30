//! java.nio.charset's Charset and the String members that convert thru one (docs/APK.md "Charsets"): the charsets every Java platform must have (UTF-8, UTF-16 and its two byte orders, ISO-8859-1, US-ASCII), each one object of the library's, UTF-8 the default as on Android; malformed input decoded as U+FFFD and unmappable characters encoded as `?`, Java's replacements.

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::vec::Vec;

/// The charsets: Java's canonical name and the aliases `forName` takes for it (compared without regard to ASCII case).
const CHARSETS: [(&str, &[&str]); 6] = [
    ("UTF-8", &["utf8", "unicode-1-1-utf-8"]),
    ("UTF-16", &["utf16", "unicode"]),
    ("UTF-16BE", &["utf_16be", "x-utf-16be", "unicodebigunmarked"]),
    ("UTF-16LE", &["utf_16le", "x-utf-16le", "unicodelittleunmarked"]),
    ("ISO-8859-1", &["iso8859_1", "iso_8859_1", "latin1", "l1", "iso-latin-1", "8859_1", "cp819", "ibm819"]),
    ("US-ASCII", &["ascii", "iso646-us", "us", "ascii7", "646", "cp367", "ibm367"]),
];
const UTF8: usize = 0;
const UTF16: usize = 1;
const UTF16BE: usize = 2;
const UTF16LE: usize = 3;
const LATIN1: usize = 4;
const ASCII: usize = 5;

/// The charset objects, made at first use and kept.
static mut MADE: [i64; 6] = [0; 6];
/// The Charset object of entry `k` (its area's word 0 the entry).
fn charset(k: usize) -> i64 {
    let made = unsafe { &mut *core::ptr::addr_of_mut!(MADE) };
    if made[k] == 0 {
        let c = object::new(object::id_named("java.nio.charset.Charset"));
        unsafe { set_word(c, 0, k as i64) };
        object::keep(c);
        made[k] = c;
    }
    made[k]
}
/// The entry a charset name names, or None.
fn lookup(name: &str) -> Option<usize> {
    CHARSETS.iter().position(|(n, aliases)| n.eq_ignore_ascii_case(name) || aliases.iter().any(|a| a.eq_ignore_ascii_case(name)))
}
/// The entry of a Charset object (a charset the library made).
unsafe fn entry(c: i64) -> usize {
    unsafe { word(c, 0) as usize }
}

/// `Charset.forName(Ljava/lang/String;)…`: the charset of that name; UnsupportedCharsetException for one the library has not (Java's for a legal name it does not support).
pub unsafe fn for_name(name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let n = unsafe { jstring::to_rust(name) };
    match lookup(&n) {
        Some(k) => Ret::of(charset(k)),
        None => Ret::throw(object::throw_named("java.nio.charset.UnsupportedCharsetException", name)),
    }
}
/// `Charset.isSupported(Ljava/lang/String;)Z`.
pub unsafe fn is_supported(name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    Ret::of(lookup(&unsafe { jstring::to_rust(name) }).is_some() as i64)
}
/// `Charset.defaultCharset()…`: UTF-8, Android's.
pub fn default_charset() -> Ret {
    Ret::of(charset(UTF8))
}
/// `StandardCharsets.UTF_8` and the rest.
pub fn utf_8() -> Ret {
    Ret::of(charset(UTF8))
}
pub fn utf_16() -> Ret {
    Ret::of(charset(UTF16))
}
pub fn utf_16be() -> Ret {
    Ret::of(charset(UTF16BE))
}
pub fn utf_16le() -> Ret {
    Ret::of(charset(UTF16LE))
}
pub fn iso_8859_1() -> Ret {
    Ret::of(charset(LATIN1))
}
pub fn us_ascii() -> Ret {
    Ret::of(charset(ASCII))
}
/// `Charset.name()Ljava/lang/String;` (and `displayName()`, `toString()`).
pub unsafe fn name(this: i64) -> Ret {
    Ret::of(jstring::from_str(CHARSETS[unsafe { entry(this) }].0))
}
/// `Charset.compareTo(…)I`: by canonical name without regard to case, as Java's.
pub unsafe fn compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let (a, b) = (CHARSETS[unsafe { entry(this) }].0, CHARSETS[unsafe { entry(other) }].0);
    Ret::of(a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()) as i64)
}

/// UTF-16 units decoded from `b` in charset `k`.
pub fn decode(k: usize, b: &[u8]) -> Vec<u16> {
    match k {
        UTF8 => alloc::string::String::from_utf8_lossy(b).encode_utf16().collect(),
        UTF16 | UTF16BE | UTF16LE => {
            // UTF-16 reads a byte-order mark and takes big-endian without one (Java's).
            let (mut little, mut at) = (k == UTF16LE, 0);
            if k == UTF16 && b.len() >= 2 {
                match (b[0], b[1]) {
                    (0xFE, 0xFF) => at = 2,
                    (0xFF, 0xFE) => {
                        little = true;
                        at = 2;
                    }
                    _ => {}
                }
            }
            let mut out: Vec<u16> = b[at..].chunks_exact(2).map(|p| if little { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
            // A lone last byte is malformed input.
            if (b.len() - at) % 2 == 1 {
                out.push(0xFFFD);
            }
            out
        }
        LATIN1 => b.iter().map(|&x| u16::from(x)).collect(),
        _ => b.iter().map(|&x| if x < 0x80 { u16::from(x) } else { 0xFFFD }).collect(),
    }
}
/// The bytes of UTF-16 units `u` in charset `k`.
pub fn encode(k: usize, u: &[u16]) -> Vec<u8> {
    match k {
        UTF8 => {
            let mut out = Vec::with_capacity(u.len());
            for c in char::decode_utf16(u.iter().copied()) {
                let mut buf = [0u8; 4];
                // An unpaired surrogate is unmappable: Java writes `?`.
                out.extend_from_slice(c.unwrap_or('?').encode_utf8(&mut buf).as_bytes());
            }
            out
        }
        UTF16 => {
            let mut out = alloc::vec![0xFE, 0xFF];
            for &x in u {
                out.extend_from_slice(&x.to_be_bytes());
            }
            out
        }
        UTF16BE => u.iter().flat_map(|x| x.to_be_bytes()).collect(),
        UTF16LE => u.iter().flat_map(|x| x.to_le_bytes()).collect(),
        LATIN1 => u.iter().map(|&x| if x < 0x100 { x as u8 } else { b'?' }).collect(),
        _ => u.iter().map(|&x| if x < 0x80 { x as u8 } else { b'?' }).collect(),
    }
}

/// A new byte[] of `b`.
fn bytes_array(b: &[u8]) -> i64 {
    let a = object::new_array(object::id_named("[B"), b.len(), 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), (a as *mut u8).add(16), b.len()) };
    a
}
/// `String.getBytes()[B` (UTF-8), `getBytes(Ljava/nio/charset/Charset;)[B`, `getBytes(Ljava/lang/String;)[B` (UnsupportedEncodingException for a name the library has not).
pub unsafe fn get_bytes(this: i64) -> Ret {
    Ret::of(bytes_array(&encode(UTF8, unsafe { jstring::units(this) })))
}
pub unsafe fn get_bytes_charset(this: i64, c: i64) -> Ret {
    if c == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    Ret::of(bytes_array(&encode(unsafe { entry(c) }, unsafe { jstring::units(this) })))
}
pub unsafe fn get_bytes_named(this: i64, name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    match lookup(&unsafe { jstring::to_rust(name) }) {
        Some(k) => Ret::of(bytes_array(&encode(k, unsafe { jstring::units(this) }))),
        None => Ret::throw(object::throw_named("java.io.UnsupportedEncodingException", name)),
    }
}
/// A byte[]'s bytes `off` to `off + len`; IndexOutOfBoundsException for a range outside it (Java's).
/// WHY the test: the offset and length are the app's.
unsafe fn range<'a>(b: i64, off: i64, len: i64) -> Result<&'a [u8], i64> {
    if b == 0 {
        return Err(object::throw(abi::NULL_POINTER));
    }
    let n = unsafe { word(b, 0) };
    if off < 0 || len < 0 || off > n - len {
        return Err(object::throw_named("java.lang.StringIndexOutOfBoundsException", 0));
    }
    Ok(unsafe { core::slice::from_raw_parts((b as *const u8).add(16 + off as usize), len as usize) })
}
/// `String.<init>([BII)…` (UTF-8), `<init>([BIILjava/nio/charset/Charset;)…`, `<init>([BIILjava/lang/String;)…`, `<init>([BLjava/nio/charset/Charset;)…`, as factories (`new String` calls them).
pub unsafe fn new_range(b: i64, off: i64, len: i64) -> Ret {
    match unsafe { range(b, off, len) } {
        Ok(s) => Ret::of(jstring::new(&decode(UTF8, s))),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn new_range_charset(b: i64, off: i64, len: i64, c: i64) -> Ret {
    if c == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    match unsafe { range(b, off, len) } {
        Ok(s) => Ret::of(jstring::new(&decode(unsafe { entry(c) }, s))),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn new_range_named(b: i64, off: i64, len: i64, name: i64) -> Ret {
    if name == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let Some(k) = lookup(&unsafe { jstring::to_rust(name) }) else { return Ret::throw(object::throw_named("java.io.UnsupportedEncodingException", name)) };
    match unsafe { range(b, off, len) } {
        Ok(s) => Ret::of(jstring::new(&decode(k, s))),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn new_charset(b: i64, c: i64) -> Ret {
    if b == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    unsafe { new_range_charset(b, 0, word(b, 0), c) }
}
pub unsafe fn new_named(b: i64, name: i64) -> Ret {
    if b == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    unsafe { new_range_named(b, 0, word(b, 0), name) }
}
/// `String.<init>([BI)…` (deprecated): each byte the low half of a unit whose high half is `hibyte`.
pub unsafe fn new_hibyte(b: i64, hibyte: i64) -> Ret {
    if b == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let s = unsafe { core::slice::from_raw_parts((b as *const u8).add(16), word(b, 0) as usize) };
    let u: Vec<u16> = s.iter().map(|&x| (((hibyte & 0xFF) as u16) << 8) | u16::from(x)).collect();
    Ret::of(jstring::new(&u))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each charset round-trips text it can hold, and replaces as Java does what it cannot.
    #[test]
    fn charsets_convert_as_java_does() {
        let u: Vec<u16> = "Keep \u{e9}\u{1F600}".encode_utf16().collect();
        for k in [UTF8, UTF16, UTF16BE, UTF16LE] {
            assert_eq!(decode(k, &encode(k, &u)), u);
        }
        assert_eq!(encode(LATIN1, &u), b"Keep \xe9??");
        assert_eq!(encode(ASCII, &u), b"Keep ???");
        assert_eq!(decode(UTF16, &[0xFF, 0xFE, b'A', 0]), [u16::from(b'A')]);
        assert_eq!(decode(UTF8, &[b'a', 0xC3]), [u16::from(b'a'), 0xFFFD]);
        assert_eq!(lookup("utf8"), Some(UTF8));
        assert_eq!(lookup("Latin1"), Some(LATIN1));
        assert_eq!(lookup("EBCDIC"), None);
    }
}
