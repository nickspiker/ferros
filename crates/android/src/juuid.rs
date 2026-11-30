//! java.util.UUID (docs/APK.md "The library"): its two 64-bit halves, `randomUUID` a version-4 UUID from the entropy grant (122 random bits, Java's version and variant bits set), the text form Java writes and reads (`8-4-4-4-12` hexadecimal; `fromString` takes Java's shorter groups too), compared as Java compares (each half signed).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};

/// A UUID's area: word 0 its most significant half, word 1 its least.
const MOST: usize = 0;
const LEAST: usize = 1;

fn new_uuid(most: i64, least: i64) -> i64 {
    let u = object::new(object::id_named("java.util.UUID"));
    unsafe {
        set_word(u, MOST, most);
        set_word(u, LEAST, least);
    }
    u
}
/// `UUID.<init>(JJ)V`, `getMostSignificantBits()J`, `getLeastSignificantBits()J`.
pub unsafe fn init(this: i64, most: i64, least: i64) -> i64 {
    unsafe {
        set_word(this, MOST, most);
        set_word(this, LEAST, least);
    }
    0
}
pub unsafe fn most(this: i64) -> Ret {
    Ret::of(unsafe { word(this, MOST) })
}
pub unsafe fn least(this: i64) -> Ret {
    Ret::of(unsafe { word(this, LEAST) })
}
/// `UUID.randomUUID()…`: 16 bytes of the entropy grant, version 4 and the IETF variant set (Java's); an IllegalStateException with no randomness behind the grant, never a weaker source.
pub fn random() -> Ret {
    let mut b = [0u8; 16];
    if !crate::jutil::entropy(&mut b) {
        return Ret::throw(object::throw_named("java.lang.IllegalStateException", jstring::from_str("no entropy grant")));
    }
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let most = i64::from_be_bytes(b[..8].try_into().unwrap());
    let least = i64::from_be_bytes(b[8..].try_into().unwrap());
    Ret::of(new_uuid(most, least))
}
/// The text Java writes: `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, lower case.
pub fn text(most: i64, least: i64) -> alloc::string::String {
    let (m, l) = (most as u64, least as u64);
    alloc::format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", m >> 32, (m >> 16) & 0xFFFF, m & 0xFFFF, l >> 48, l & 0xFFFF_FFFF_FFFF)
}
/// `UUID.toString()…`, `hashCode()I` (Java's: the xor of the halves, folded), `equals(…)Z`, `compareTo(…)I` (each half compared signed, Java's).
pub unsafe fn to_string(this: i64) -> Ret {
    Ret::of(jstring::from_str(&text(unsafe { word(this, MOST) }, unsafe { word(this, LEAST) })))
}
pub unsafe fn hash_code(this: i64) -> Ret {
    let x = unsafe { word(this, MOST) ^ word(this, LEAST) };
    Ret::of(i64::from(((x >> 32) as i32) ^ (x as i32)))
}
pub unsafe fn equals(this: i64, o: i64) -> Ret {
    if o == 0 || unsafe { object::class_of(o) } != unsafe { object::class_of(this) } {
        return Ret::of(0);
    }
    Ret::of((unsafe { word(this, MOST) == word(o, MOST) && word(this, LEAST) == word(o, LEAST) }) as i64)
}
pub unsafe fn compare_to(this: i64, o: i64) -> Ret {
    if o == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    let a = unsafe { (word(this, MOST), word(this, LEAST)) };
    let b = unsafe { (word(o, MOST), word(o, LEAST)) };
    Ret::of(a.cmp(&b) as i64)
}
/// The halves of a UUID's text as Java's `fromString` reads it: five dash-separated hexadecimal groups of at most 8, 4, 4, 4 and 12 digits; None for anything else.
pub fn parse(t: &str) -> Option<(i64, i64)> {
    let g: alloc::vec::Vec<&str> = t.split('-').collect();
    if g.len() != 5 {
        return None;
    }
    let widths = [8, 4, 4, 4, 12];
    let mut v = [0u64; 5];
    for k in 0..5 {
        if g[k].is_empty() || g[k].len() > widths[k] {
            return None;
        }
        v[k] = u64::from_str_radix(g[k], 16).ok()?;
    }
    Some((((v[0] << 32) | (v[1] << 16) | v[2]) as i64, ((v[3] << 48) | v[4]) as i64))
}
pub unsafe fn from_string(s: i64) -> Ret {
    if s == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    match parse(&unsafe { jstring::to_rust(s) }) {
        Some((m, l)) => Ret::of(new_uuid(m, l)),
        None => Ret::throw(object::throw_named("java.lang.IllegalArgumentException", s)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Java's text both ways.
    #[test]
    fn uuids_as_java_writes_them() {
        let (m, l) = parse("123e4567-e89b-12d3-a456-426614174000").unwrap();
        assert_eq!(text(m, l), "123e4567-e89b-12d3-a456-426614174000");
        assert_eq!(parse("1-2-3-4-5"), Some((0x0000_0001_0002_0003, 0x0004_0000_0000_0005)));
        assert_eq!(parse("123e4567-e89b-12d3-a456"), None);
    }
}
