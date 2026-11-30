//! java.lang's boxes and their static helpers as Keep's launch path reaches them past jlang.rs's first set (docs/APK.md "The library"): parsing in any radix, the bit twiddles, Character's UTF-16 and classification members, the boxes' comparisons and conversions, each with Java's answers (a NumberFormatException for text that is no number of the type, a float or double compared in Java's total order).

use crate::object::{self, set_word, word};
use crate::{Ret, RetF, abi, jlang, jstring};
use alloc::string::String;
use alloc::vec::Vec;

fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
fn bad_number(s: i64) -> Ret {
    Ret::throw(object::throw_named("java.lang.NumberFormatException", s))
}
unsafe fn text(s: i64) -> Option<String> {
    if s == 0 { None } else { Some(unsafe { jstring::to_rust(s) }) }
}

/// A Java integer in `radix` (2 to 36, an optional sign, at least one digit), within [min, max]; None for text that is none.
fn parse_radix(t: &str, radix: i64, min: i128, max: i128) -> Option<i64> {
    if !(2..=36).contains(&radix) {
        return None;
    }
    let (neg, digits) = match t.as_bytes().first()? {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    if digits.is_empty() {
        return None;
    }
    let mut v: i128 = 0;
    for c in digits.chars() {
        v = v * radix as i128 + i128::from(c.to_digit(radix as u32)?);
        // WHY: the text is the app's; a number past the type's range is Java's NumberFormatException, and an i128 holds any i64 times 36 before this test stops it.
        if v > max.max(-min) {
            return None;
        }
    }
    let v = if neg { -v } else { v };
    (min..=max).contains(&v).then_some(v as i64)
}
const I32: (i128, i128) = (i32::MIN as i128, i32::MAX as i128);
const I64: (i128, i128) = (i64::MIN as i128, i64::MAX as i128);
/// `Integer.parseInt(Ljava/lang/String;I)I`, `Long.parseLong(Ljava/lang/String;I)J`, `Short.parseShort(…)S`, `Byte.parseByte(…)B`, and the boxes' `valueOf(Ljava/lang/String;)…`.
pub unsafe fn parse_int_radix(s: i64, radix: i64) -> Ret {
    match unsafe { text(s) }.and_then(|t| parse_radix(&t, radix, I32.0, I32.1)) {
        Some(v) => Ret::of(v),
        None => bad_number(s),
    }
}
pub unsafe fn parse_long_radix(s: i64, radix: i64) -> Ret {
    match unsafe { text(s) }.and_then(|t| parse_radix(&t, radix, I64.0, I64.1)) {
        Some(v) => Ret::of(v),
        None => bad_number(s),
    }
}
pub unsafe fn parse_short(s: i64) -> Ret {
    match unsafe { text(s) }.and_then(|t| parse_radix(&t, 10, i16::MIN as i128, i16::MAX as i128)) {
        Some(v) => Ret::of(v),
        None => bad_number(s),
    }
}
pub unsafe fn parse_byte(s: i64) -> Ret {
    match unsafe { text(s) }.and_then(|t| parse_radix(&t, 10, i8::MIN as i128, i8::MAX as i128)) {
        Some(v) => Ret::of(v),
        None => bad_number(s),
    }
}
pub unsafe fn integer_value_of_string(s: i64) -> Ret {
    let r = unsafe { parse_int_radix(s, 10) };
    if r.thrown != 0 { r } else { jlang::integer_value_of(r.value) }
}
pub unsafe fn long_value_of_string(s: i64) -> Ret {
    let r = unsafe { parse_long_radix(s, 10) };
    if r.thrown != 0 { r } else { jlang::long_value_of(r.value) }
}
pub unsafe fn short_value_of_string(s: i64) -> Ret {
    let r = unsafe { parse_short(s) };
    if r.thrown != 0 { r } else { jlang::short_value_of(r.value) }
}
pub unsafe fn byte_value_of_string(s: i64) -> Ret {
    let r = unsafe { parse_byte(s) };
    if r.thrown != 0 { r } else { jlang::byte_value_of(r.value) }
}
/// `Long.decode(Ljava/lang/String;)…`: a sign, then `0x`, `0X` or `#` hexadecimal, a leading `0` octal, else decimal (Java's).
pub unsafe fn long_decode(s: i64) -> Ret {
    let Some(t) = (unsafe { text(s) }) else { return npe() };
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t.as_str()),
    };
    let (radix, digits) = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")).or_else(|| body.strip_prefix('#')) {
        (16, h)
    } else if body.len() > 1 && body.starts_with('0') {
        (8, &body[1..])
    } else {
        (10, body)
    };
    if digits.starts_with(['-', '+']) {
        return bad_number(s);
    }
    let signed = if neg { alloc::format!("-{digits}") } else { String::from(digits) };
    match parse_radix(&signed, radix, I64.0, I64.1) {
        Some(v) => jlang::long_value_of(v),
        None => bad_number(s),
    }
}
/// `Integer.getInteger(Ljava/lang/String;)…`: no system property holds a number (jlang's `System.getProperty`), null.
pub fn integer_get_integer(_name: i64) -> Ret {
    Ret::of(0)
}
/// Text of `v` in `radix` (Java's: lower-case digits, a sign for a negative; radix 10 outside 2 to 36).
fn to_radix(v: i128, radix: i64) -> String {
    let radix = if (2..=36).contains(&radix) { radix as i128 } else { 10 };
    if v == 0 {
        return String::from("0");
    }
    let mut n = v.abs();
    let mut out: Vec<u8> = Vec::new();
    while n > 0 {
        out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % radix) as usize]);
        n /= radix;
    }
    if v < 0 {
        out.push(b'-');
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}
/// `Integer.toString(II)…`, `Long.toString(JI)…`, `Integer.toBinaryString(I)…`, `Long.toBinaryString(J)…`, `Long.toHexString(J)…` (the last three unsigned).
pub fn integer_to_string_radix(v: i64, radix: i64) -> Ret {
    Ret::of(jstring::from_str(&to_radix(i128::from(v as i32), radix)))
}
pub fn long_to_string_radix(v: i64, radix: i64) -> Ret {
    Ret::of(jstring::from_str(&to_radix(i128::from(v), radix)))
}
pub fn integer_to_binary(v: i64) -> Ret {
    Ret::of(jstring::from_str(&to_radix(i128::from(v as u32), 2)))
}
pub fn long_to_binary(v: i64) -> Ret {
    Ret::of(jstring::from_str(&to_radix(i128::from(v as u64), 2)))
}
pub fn long_to_hex(v: i64) -> Ret {
    Ret::of(jstring::from_str(&to_radix(i128::from(v as u64), 16)))
}
/// The bit members: `Integer.lowestOneBit`, `numberOfTrailingZeros`, `reverseBytes`, `rotateRight`, `signum`; `Long.bitCount`, `numberOfLeadingZeros`, `reverseBytes`, `rotateLeft`, `rotateRight`, `signum`; `Short.reverseBytes` (Java's: an int's 32 bits, a long's 64, a rotation's distance taken modulo the width).
pub fn integer_lowest_one_bit(v: i64) -> Ret {
    let x = v as i32;
    Ret::of(i64::from(x & x.wrapping_neg()))
}
pub fn integer_trailing_zeros(v: i64) -> Ret {
    Ret::of(i64::from((v as i32).trailing_zeros()))
}
pub fn integer_reverse_bytes(v: i64) -> Ret {
    Ret::of(i64::from((v as i32).swap_bytes()))
}
pub fn integer_rotate_right(v: i64, d: i64) -> Ret {
    Ret::of(i64::from((v as i32).rotate_right((d & 31) as u32)))
}
pub fn integer_signum(v: i64) -> Ret {
    Ret::of(i64::from((v as i32).signum()))
}
pub fn long_bit_count(v: i64) -> Ret {
    Ret::of(i64::from(v.count_ones()))
}
pub fn long_leading_zeros(v: i64) -> Ret {
    Ret::of(i64::from(v.leading_zeros()))
}
pub fn long_reverse_bytes(v: i64) -> Ret {
    Ret::of(v.swap_bytes())
}
pub fn long_rotate_left(v: i64, d: i64) -> Ret {
    Ret::of(v.rotate_left((d & 63) as u32))
}
pub fn long_rotate_right(v: i64, d: i64) -> Ret {
    Ret::of(v.rotate_right((d & 63) as u32))
}
pub fn long_signum(v: i64) -> Ret {
    Ret::of(v.signum())
}
pub fn short_reverse_bytes(v: i64) -> Ret {
    Ret::of(i64::from((v as i16).swap_bytes()))
}

// ---- the boxes ----

/// Which box an object is, and its value as Java's widening reads it: (an integer, or a floating value).
enum Boxed {
    Int(i64),
    Float(f64),
}
unsafe fn boxed(b: i64) -> Option<Boxed> {
    let c = unsafe { object::class_of(b) };
    let v = unsafe { word(b, jlang::VALUE) };
    let named = |n: &str| c == object::id_named(n);
    if c == object::id(abi::INTEGER) || c == object::id(abi::LONG) || named("java.lang.Short") || named("java.lang.Byte") || named("java.lang.Character") {
        Some(Boxed::Int(v))
    } else if named("java.lang.Double") {
        Some(Boxed::Float(f64::from_bits(v as u64)))
    } else if named("java.lang.Float") {
        Some(Boxed::Float(f64::from(f32::from_bits(v as u32))))
    } else {
        None
    }
}
/// `Number.doubleValue()D`, `floatValue()F`, `byteValue()B`, `shortValue()S` (and Integer's, Long's, Double's own forms): the box's value converted as Java's casts convert it.
pub unsafe fn number_double(this: i64) -> RetF {
    match unsafe { boxed(this) } {
        Some(Boxed::Int(v)) => RetF { value: v as f64, thrown: 0 },
        Some(Boxed::Float(f)) => RetF { value: f, thrown: 0 },
        None => RetF { value: 0., thrown: object::throw_named("java.lang.AbstractMethodError", jstring::from_str("doubleValue()")) },
    }
}
pub unsafe fn number_float(this: i64) -> RetF {
    let d = unsafe { number_double(this) };
    RetF { value: f64::from(d.value as f32), thrown: d.thrown }
}
/// A floating value to an integer as Java's cast does: NaN to 0, past the range to its end (Rust's `as` is Java's here).
fn to_int(f: f64) -> i64 {
    f as i64
}
pub unsafe fn number_byte(this: i64) -> Ret {
    match unsafe { boxed(this) } {
        Some(Boxed::Int(v)) => Ret::of(i64::from(v as i8)),
        Some(Boxed::Float(f)) => Ret::of(i64::from(to_int(f) as i32 as i8)),
        None => npe(),
    }
}
pub unsafe fn number_short(this: i64) -> Ret {
    match unsafe { boxed(this) } {
        Some(Boxed::Int(v)) => Ret::of(i64::from(v as i16)),
        Some(Boxed::Float(f)) => Ret::of(i64::from(to_int(f) as i32 as i16)),
        None => npe(),
    }
}
/// `compareTo(Ljava/lang/Object;)I` of Long, Integer, Short, Byte, Character, Boolean (false before true), Double and Float (Java's total order).
pub unsafe fn compare_to(this: i64, other: i64) -> Ret {
    if other == 0 {
        return npe();
    }
    match unsafe { (boxed(this), boxed(other)) } {
        (Some(Boxed::Float(a)), Some(Boxed::Float(b))) => jlang::double_compare(a, b),
        _ => unsafe { jlang::box_compare_to(this, other) },
    }
}
/// `Boolean.compare(ZZ)I`, `Boolean.valueOf(Ljava/lang/String;)…` (true for "true" in any case).
pub fn boolean_compare(a: i64, b: i64) -> Ret {
    Ret::of((a != 0) as i64 - (b != 0) as i64)
}
pub unsafe fn boolean_value_of_string(s: i64) -> Ret {
    let t = unsafe { text(s) }.is_some_and(|t| t.eq_ignore_ascii_case("true"));
    jlang::boolean_value_of(t as i64)
}
/// `Double.<init>(D)V`, `Float.<init>(F)V`: the box's value (their bits).
pub unsafe fn double_init(this: i64, v: f64) -> i64 {
    unsafe { set_word(this, jlang::VALUE, v.to_bits() as i64) };
    0
}
pub unsafe fn float_init(this: i64, v: f64) -> i64 {
    unsafe { set_word(this, jlang::VALUE, i64::from((v as f32).to_bits())) };
    0
}
/// `Double.isNaN(D)Z`, `isInfinite(D)Z` and their instance forms; Float's the same.
pub fn is_nan(v: f64) -> Ret {
    Ret::of(v.is_nan() as i64)
}
pub fn is_infinite(v: f64) -> Ret {
    Ret::of(v.is_infinite() as i64)
}
pub unsafe fn box_is_nan(this: i64) -> Ret {
    is_nan(unsafe { number_double(this) }.value)
}
pub unsafe fn box_is_infinite(this: i64) -> Ret {
    is_infinite(unsafe { number_double(this) }.value)
}
/// `Float.compare(FF)I`: Java's total order.
pub fn float_compare(a: f64, b: f64) -> Ret {
    jlang::double_compare(f64::from(a as f32), f64::from(b as f32))
}
/// A Java floating literal: white space around it ignored, an optional `d`, `D`, `f` or `F` at its end, `NaN` and `Infinity` (with a sign); None for anything else.
fn parse_float_text(t: &str) -> Option<f64> {
    let t = t.trim_matches(|c: char| c <= ' ');
    let body = t.strip_suffix(['d', 'D', 'f', 'F']).unwrap_or(t);
    match body {
        "NaN" => return Some(f64::NAN),
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    // Rust takes words Java does not ("inf", "nan" in any case): only digits, a point, an exponent and signs pass here.
    if body.is_empty() || !body.bytes().all(|c| c.is_ascii_digit() || b".eE+-".contains(&c)) {
        return None;
    }
    body.parse::<f64>().ok()
}
/// `Double.parseDouble(Ljava/lang/String;)D`, `valueOf(Ljava/lang/String;)…`, `Float.parseFloat(…)F`, `valueOf(…)…`, `Double.toString(D)…`.
pub unsafe fn parse_double(s: i64) -> RetF {
    match unsafe { text(s) }.as_deref().map(parse_float_text) {
        Some(Some(v)) => RetF { value: v, thrown: 0 },
        Some(None) => RetF { value: 0., thrown: bad_number(s).thrown },
        None => RetF { value: 0., thrown: npe().thrown },
    }
}
pub unsafe fn parse_float(s: i64) -> RetF {
    let r = unsafe { parse_double(s) };
    RetF { value: f64::from(r.value as f32), thrown: r.thrown }
}
pub unsafe fn double_value_of_string(s: i64) -> Ret {
    let r = unsafe { parse_double(s) };
    if r.thrown != 0 { Ret::throw(r.thrown) } else { jlang::double_value_of(r.value) }
}
pub unsafe fn float_value_of_string(s: i64) -> Ret {
    let r = unsafe { parse_float(s) };
    if r.thrown != 0 { Ret::throw(r.thrown) } else { jlang::float_value_of(r.value) }
}
pub fn double_to_string(v: f64) -> Ret {
    Ret::of(jstring::from_str(&jstring::java_double(v, false)))
}

// ---- Character ----

/// `Character.charCount(I)I`, `isSupplementaryCodePoint(I)Z`, `isValidCodePoint(I)Z`, `highSurrogate(I)C`, `lowSurrogate(I)C`, `isHighSurrogate(C)Z`, `isLowSurrogate(C)Z`, `isSurrogate(C)Z`, `isSurrogatePair(CC)Z`, `toCodePoint(CC)I`, `toChars(I)[C`: UTF-16 as Java defines it.
pub fn char_count(cp: i64) -> Ret {
    Ret::of(if cp >= 0x10000 { 2 } else { 1 })
}
pub fn is_supplementary(cp: i64) -> Ret {
    Ret::of((0x10000..=0x10FFFF).contains(&cp) as i64)
}
pub fn is_valid_code_point(cp: i64) -> Ret {
    Ret::of((0..=0x10FFFF).contains(&cp) as i64)
}
pub fn high_surrogate(cp: i64) -> Ret {
    Ret::of(((cp >> 10) + 0xD800 - (0x10000 >> 10)) & 0xFFFF)
}
pub fn low_surrogate(cp: i64) -> Ret {
    Ret::of((cp & 0x3FF) + 0xDC00)
}
pub fn is_high_surrogate(c: i64) -> Ret {
    Ret::of((0xD800..=0xDBFF).contains(&(c & 0xFFFF)) as i64)
}
pub fn is_low_surrogate(c: i64) -> Ret {
    Ret::of((0xDC00..=0xDFFF).contains(&(c & 0xFFFF)) as i64)
}
pub fn is_surrogate(c: i64) -> Ret {
    Ret::of((0xD800..=0xDFFF).contains(&(c & 0xFFFF)) as i64)
}
pub fn is_surrogate_pair(h: i64, l: i64) -> Ret {
    Ret::of((is_high_surrogate(h).value != 0 && is_low_surrogate(l).value != 0) as i64)
}
pub fn to_code_point(h: i64, l: i64) -> Ret {
    Ret::of((((h & 0xFFFF) - 0xD800) << 10) + ((l & 0xFFFF) - 0xDC00) + 0x10000)
}
pub fn to_chars(cp: i64) -> Ret {
    if !(0..=0x10FFFF).contains(&cp) {
        return Ret::throw(object::throw(abi::ILLEGAL_ARGUMENT));
    }
    let units: Vec<i64> = if cp >= 0x10000 { alloc::vec![high_surrogate(cp).value, low_surrogate(cp).value] } else { alloc::vec![cp] };
    let a = object::new_array(object::id_named("[C"), units.len(), 2);
    for (k, &u) in units.iter().enumerate() {
        unsafe { ((a as *mut u8).add(16 + 2 * k) as *mut u16).write(u as u16) };
    }
    Ret::of(a)
}
/// `Character.codePointAt(Ljava/lang/CharSequence;I)I`, `codePointBefore(Ljava/lang/CharSequence;I)I`: a surrogate pair read as one; StringIndexOutOfBoundsException outside the sequence.
/// WHY the tests: the index is the app's.
pub unsafe fn code_point_at(s: i64, k: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    let u = unsafe { jstring::sequence(s) };
    if k < 0 || k >= u.len() as i64 {
        return Ret::throw(object::throw_named("java.lang.StringIndexOutOfBoundsException", 0));
    }
    let k = k as usize;
    let h = i64::from(u[k]);
    if is_high_surrogate(h).value != 0 && k + 1 < u.len() && is_low_surrogate(i64::from(u[k + 1])).value != 0 {
        return to_code_point(h, i64::from(u[k + 1]));
    }
    Ret::of(h)
}
pub unsafe fn code_point_before(s: i64, k: i64) -> Ret {
    if s == 0 {
        return npe();
    }
    let u = unsafe { jstring::sequence(s) };
    if k < 1 || k > u.len() as i64 {
        return Ret::throw(object::throw_named("java.lang.StringIndexOutOfBoundsException", 0));
    }
    let k = k as usize;
    let l = i64::from(u[k - 1]);
    if is_low_surrogate(l).value != 0 && k >= 2 && is_high_surrogate(i64::from(u[k - 2])).value != 0 {
        return to_code_point(i64::from(u[k - 2]), l);
    }
    Ret::of(l)
}
fn ch(cp: i64) -> Option<char> {
    char::from_u32(cp as u32)
}
/// `Character.digit(CI)I` (-1 for none), `forDigit(II)C` (0 for none).
pub fn digit(c: i64, radix: i64) -> Ret {
    if !(2..=36).contains(&radix) {
        return Ret::of(-1);
    }
    Ret::of(ch(c).and_then(|x| x.to_digit(radix as u32)).map_or(-1, i64::from))
}
pub fn for_digit(d: i64, radix: i64) -> Ret {
    if !(2..=36).contains(&radix) || !(0..radix).contains(&d) {
        return Ret::of(0);
    }
    Ret::of(i64::from(b"0123456789abcdefghijklmnopqrstuvwxyz"[d as usize]))
}
/// The classifications by Rust's Unicode tables: `isLetter(I)Z`, `isLetterOrDigit(C)Z` and `(I)Z`, `isLowerCase(C)Z`, `isUpperCase(C)Z`, `isISOControl(C)Z`, `isSpaceChar(C)Z` (the space separators), `isWhitespace(I)Z` (Java's: white space but no non-breaking space), `toTitleCase(C)C` (the upper case, which is the title case for every letter but the few digraphs).
pub fn is_letter(cp: i64) -> Ret {
    Ret::of(ch(cp).is_some_and(char::is_alphabetic) as i64)
}
pub fn is_letter_or_digit(cp: i64) -> Ret {
    Ret::of(ch(cp).is_some_and(char::is_alphanumeric) as i64)
}
pub fn is_lower_case(cp: i64) -> Ret {
    Ret::of(ch(cp).is_some_and(char::is_lowercase) as i64)
}
pub fn is_upper_case(cp: i64) -> Ret {
    Ret::of(ch(cp).is_some_and(char::is_uppercase) as i64)
}
pub fn is_iso_control(cp: i64) -> Ret {
    Ret::of(((0..=0x1F).contains(&cp) || (0x7F..=0x9F).contains(&cp)) as i64)
}
pub fn is_space_char(cp: i64) -> Ret {
    Ret::of(matches!(cp, 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000) as i64)
}
pub fn is_whitespace_cp(cp: i64) -> Ret {
    jlang::character_is_whitespace(cp)
}
pub fn to_title_case(c: i64) -> Ret {
    jlang::character_to_upper(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Java's answers for parsing, radix text and the UTF-16 members.
    #[test]
    fn numbers_as_java_reads_them() {
        assert_eq!(parse_radix("-ff", 16, I32.0, I32.1), Some(-255));
        assert_eq!(parse_radix("2147483648", 10, I32.0, I32.1), None);
        assert_eq!(parse_radix("-2147483648", 10, I32.0, I32.1), Some(i32::MIN as i64));
        assert_eq!(parse_radix("12z", 10, I32.0, I32.1), None);
        assert_eq!(parse_radix("+", 10, I32.0, I32.1), None);
        assert_eq!(to_radix(-255, 16), "-ff");
        assert_eq!(to_radix(i128::from(u32::MAX), 2).len(), 32);
        assert_eq!(parse_float_text(" 1.5f "), Some(1.5));
        assert_eq!(parse_float_text("inf"), None);
        assert!(parse_float_text("NaN").unwrap().is_nan());
        assert_eq!(to_code_point(high_surrogate(0x1F600).value, low_surrogate(0x1F600).value).value, 0x1F600);
        assert_eq!(digit('z' as i64, 36).value, 35);
        assert_eq!(for_digit(11, 16).value, 'b' as i64);
    }
}
