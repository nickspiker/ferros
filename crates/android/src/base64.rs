//! `android.util.Base64` as Android writes and reads it, because the app's own code calls it (docs/APK.md "Base64"): ferros keeps no Base64 of its own anywhere, and this is the app's API, its bytes the app's to encode.
//! Flags as Android's: NO_PADDING 1, NO_WRAP 2 (else a line break every 76 characters and one at the end), CRLF 4 (breaks as `\r\n`), URL_SAFE 8 (`-` and `_` for `+` and `/`); decoding takes either alphabet's characters as the flag says, passes over white space, and refuses anything else with Android's IllegalArgumentException("bad base-64").

use crate::object::{self, word};
use crate::{Ret, abi, jstring};
use alloc::vec::Vec;

const NO_PADDING: i64 = 1;
const NO_WRAP: i64 = 2;
const CRLF: i64 = 4;
const URL_SAFE: i64 = 8;
/// Android's line length when it wraps.
const LINE: usize = 76;

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// The text of `b` under `flags`.
pub fn encode(b: &[u8], flags: i64) -> Vec<u8> {
    let table = if flags & URL_SAFE != 0 { URL } else { STANDARD };
    let mut out = Vec::with_capacity(b.len().div_ceil(3) * 4 + b.len() / 54 + 2);
    let mut line = 0;
    let newline = |out: &mut Vec<u8>| {
        if flags & CRLF != 0 {
            out.push(b'\r');
        }
        out.push(b'\n');
    };
    for chunk in b.chunks(3) {
        // WHY `get`: the last chunk may hold one or two bytes; the missing ones are zero bits, as Base64 defines them (the padding says how many).
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        let chars = chunk.len() + 1;
        for k in 0..4 {
            if k < chars {
                out.push(table[(n >> (18 - 6 * k) & 63) as usize]);
            } else if flags & NO_PADDING == 0 {
                out.push(b'=');
            }
        }
        line += 4;
        if flags & NO_WRAP == 0 && line == LINE {
            newline(&mut out);
            line = 0;
        }
    }
    if flags & NO_WRAP == 0 && line > 0 {
        newline(&mut out);
    }
    out
}
/// The bytes of text `t` under `flags`, or None for text Android refuses.
pub fn decode(t: &[u8], flags: i64) -> Option<Vec<u8>> {
    let table = if flags & URL_SAFE != 0 { URL } else { STANDARD };
    let mut vals: Vec<u8> = Vec::with_capacity(t.len());
    let mut padding = 0;
    for &c in t {
        match c {
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            b'=' => padding += 1,
            _ => {
                if padding > 0 {
                    return None;
                }
                vals.push(table.iter().position(|&x| x == c)? as u8);
            }
        }
    }
    // A last group of one character, or padding past two, is no encoding.
    if vals.len() % 4 == 1 || padding > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for g in vals.chunks(4) {
        let n = g.iter().enumerate().fold(0u32, |acc, (k, &v)| acc | (u32::from(v) << (18 - 6 * k)));
        out.push((n >> 16) as u8);
        if g.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if g.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

fn bytes_array(b: &[u8]) -> i64 {
    let a = object::new_array(object::id_named("[B"), b.len(), 1);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), (a as *mut u8).add(16), b.len()) };
    a
}
/// A byte[]'s bytes `off` to `off + len`; Android's IllegalArgumentException outside it.
/// WHY the test: the offset and length are the app's.
unsafe fn range<'a>(b: i64, off: i64, len: i64) -> Result<&'a [u8], i64> {
    if b == 0 {
        return Err(object::throw(abi::NULL_POINTER));
    }
    let n = unsafe { word(b, 0) };
    if off < 0 || len < 0 || off > n - len {
        return Err(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    Ok(unsafe { core::slice::from_raw_parts((b as *const u8).add(16 + off as usize), len as usize) })
}
/// `Base64.encode([BI)[B`, `encode([BIII)[B`, `encodeToString([BI)…`, `encodeToString([BIII)…`.
pub unsafe fn encode_bytes(b: i64, flags: i64) -> Ret {
    if b == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    unsafe { encode_bytes_range(b, 0, word(b, 0), flags) }
}
pub unsafe fn encode_bytes_range(b: i64, off: i64, len: i64, flags: i64) -> Ret {
    match unsafe { range(b, off, len) } {
        Ok(s) => Ret::of(bytes_array(&encode(s, flags))),
        Err(t) => Ret::throw(t),
    }
}
pub unsafe fn encode_to_string(b: i64, flags: i64) -> Ret {
    if b == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    unsafe { encode_to_string_range(b, 0, word(b, 0), flags) }
}
pub unsafe fn encode_to_string_range(b: i64, off: i64, len: i64, flags: i64) -> Ret {
    match unsafe { range(b, off, len) } {
        // The text is ASCII: each byte one UTF-16 unit.
        Ok(s) => Ret::of(jstring::new(&encode(s, flags).iter().map(|&c| u16::from(c)).collect::<Vec<u16>>())),
        Err(t) => Ret::throw(t),
    }
}
/// `Base64.decode(Ljava/lang/String;I)[B`, `decode([BI)[B`, `decode([BIII)[B`.
pub unsafe fn decode_string(s: i64, flags: i64) -> Ret {
    if s == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    // A unit past ASCII is no Base64 character: it maps to one the decoder refuses.
    let t: Vec<u8> = unsafe { jstring::units(s) }.iter().map(|&u| if u < 0x80 { u as u8 } else { b'!' }).collect();
    match decode(&t, flags) {
        Some(b) => Ret::of(bytes_array(&b)),
        None => Ret::throw(object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("bad base-64"))),
    }
}
pub unsafe fn decode_bytes(b: i64, flags: i64) -> Ret {
    if b == 0 {
        return Ret::throw(object::throw(abi::NULL_POINTER));
    }
    unsafe { decode_bytes_range(b, 0, word(b, 0), flags) }
}
pub unsafe fn decode_bytes_range(b: i64, off: i64, len: i64, flags: i64) -> Ret {
    let s = match unsafe { range(b, off, len) } {
        Ok(s) => s,
        Err(t) => return Ret::throw(t),
    };
    match decode(s, flags) {
        Some(out) => Ret::of(bytes_array(&out)),
        None => Ret::throw(object::throw_named("java.lang.IllegalArgumentException", jstring::from_str("bad base-64"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Android's answers: padding, the URL alphabet, the 76-character lines and the trailing line break, and the refusal.
    #[test]
    fn base64_as_android_writes_it() {
        assert_eq!(encode(b"Keep", NO_WRAP), b"S2VlcA==");
        assert_eq!(encode(b"Keep", NO_WRAP | NO_PADDING), b"S2VlcA");
        assert_eq!(encode(&[0xFB, 0xFF], NO_WRAP | URL_SAFE), b"-_8=");
        assert_eq!(encode(b"Keep", 0), b"S2VlcA==\n");
        let long = encode(&[0u8; 60], 0);
        assert_eq!(long.iter().position(|&c| c == b'\n'), Some(76));
        assert_eq!(decode(b"S2Vl\ncA==", 0).unwrap(), b"Keep");
        assert_eq!(decode(b"S2VlcA", 0).unwrap(), b"Keep");
        assert_eq!(decode(b"-_8=", URL_SAFE).unwrap(), [0xFB, 0xFF]);
        assert!(decode(b"S2V*", 0).is_none());
        assert!(decode(b"S", 0).is_none());
    }
}
