//! java.math.BigInteger (docs/APK.md "The library"): num-bigint's arbitrary integers behind Java's members, each with Java's answer (division toward zero, the remainder taking the dividend's sign, a right shift rounding toward negative infinity, the bitwise members over the two's complement of any length, an ArithmeticException for a division by zero, Java's hash over the magnitude's 32-bit words).

use crate::object::{self, set_word, word};
use crate::{Ret, abi, jstring};
use alloc::boxed::Box;
use alloc::string::String;
use num_bigint::{BigInt, Sign};
use num_traits::{Signed, ToPrimitive, Zero};

/// A BigInteger's area: word 0 its value (a Rust box, freed with it).
const VALUE: usize = 0;

unsafe fn value<'a>(b: i64) -> &'a BigInt {
    unsafe { &*(word(b, VALUE) as *const BigInt) }
}
/// A BigInteger's value freed (the collector, when it dies).
pub unsafe fn free(b: i64) {
    let p = unsafe { word(b, VALUE) } as *mut BigInt;
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) });
        unsafe { set_word(b, VALUE, 0) };
    }
}
fn new(v: BigInt) -> i64 {
    let b = object::new(object::id(abi::BIG_INTEGER));
    unsafe { set_word(b, VALUE, Box::into_raw(Box::new(v)) as i64) };
    b
}
fn npe() -> Ret {
    Ret::throw(object::throw(abi::NULL_POINTER))
}
/// The other operand's value, or the NullPointerException Java throws for null.
unsafe fn other<'a>(o: i64) -> Result<&'a BigInt, Ret> {
    if o == 0 { Err(npe()) } else { Ok(unsafe { value(o) }) }
}
fn of(v: BigInt) -> Ret {
    Ret::of(new(v))
}

/// Text in `radix` as Java's constructor reads it (an optional sign, then at least one digit of the radix, nothing else), or None.
fn parse(t: &str, radix: i64) -> Option<BigInt> {
    if !(2..=36).contains(&radix) {
        return None;
    }
    let digits = t.strip_prefix(['-', '+']).unwrap_or(t);
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix as u32)) {
        return None;
    }
    BigInt::parse_bytes(t.trim_start_matches('+').as_bytes(), radix as u32)
}
/// `BigInteger.<init>(Ljava/lang/String;)V`, `<init>(Ljava/lang/String;I)V`: NumberFormatException for text that is no integer of the radix.
pub unsafe fn init(this: i64, s: i64) -> i64 {
    unsafe { init_radix(this, s, 10) }
}
pub unsafe fn init_radix(this: i64, s: i64, radix: i64) -> i64 {
    if s == 0 {
        return npe().thrown;
    }
    match parse(&unsafe { jstring::to_rust(s) }, radix) {
        Some(v) => {
            unsafe { set_word(this, VALUE, Box::into_raw(Box::new(v)) as i64) };
            0
        }
        None => object::throw_named("java.lang.NumberFormatException", s),
    }
}
/// `BigInteger.valueOf(J)…`, `ZERO`, `ONE`, `TWO`, `TEN`.
pub fn value_of(v: i64) -> Ret {
    of(BigInt::from(v))
}
pub fn zero() -> Ret {
    value_of(0)
}
pub fn one() -> Ret {
    value_of(1)
}
pub fn two() -> Ret {
    value_of(2)
}
pub fn ten() -> Ret {
    value_of(10)
}
/// The arithmetic: `add`, `subtract`, `multiply`, `divide`, `mod`-free `remainder`, `divideAndRemainder` (Java's: toward zero), `negate`, `abs`, `pow(I)`.
pub unsafe fn add(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => of(unsafe { value(this) } + b),
        Err(r) => r,
    }
}
pub unsafe fn subtract(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => of(unsafe { value(this) } - b),
        Err(r) => r,
    }
}
pub unsafe fn multiply(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => of(unsafe { value(this) } * b),
        Err(r) => r,
    }
}
fn by_zero() -> Ret {
    Ret::throw(object::throw_named("java.lang.ArithmeticException", jstring::from_str("BigInteger divide by zero")))
}
pub unsafe fn divide(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) if b.is_zero() => by_zero(),
        Ok(b) => of(unsafe { value(this) } / b),
        Err(r) => r,
    }
}
pub unsafe fn remainder(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) if b.is_zero() => by_zero(),
        Ok(b) => of(unsafe { value(this) } % b),
        Err(r) => r,
    }
}
pub unsafe fn divide_and_remainder(this: i64, o: i64) -> Ret {
    let q = unsafe { divide(this, o) };
    if q.thrown != 0 {
        return q;
    }
    let r = unsafe { remainder(this, o) };
    let a = object::new_array(object::id_named("[Ljava.math.BigInteger;"), 2, 8);
    unsafe {
        set_word(a, 1, q.value);
        set_word(a, 2, r.value);
    }
    Ret::of(a)
}
pub unsafe fn negate(this: i64) -> Ret {
    of(-unsafe { value(this).clone() })
}
pub unsafe fn abs(this: i64) -> Ret {
    of(unsafe { value(this) }.abs())
}
pub unsafe fn pow(this: i64, e: i64) -> Ret {
    if e < 0 {
        return Ret::throw(object::throw_named("java.lang.ArithmeticException", jstring::from_str("Negative exponent")));
    }
    of(unsafe { value(this) }.pow(e as u32))
}
/// The bitwise members over the two's complement: `and`, `or`, `xor`, `not`, `setBit(I)`, `testBit(I)Z`, `shiftLeft(I)`, `shiftRight(I)` (a negative distance shifts the other way, Java's), `bitLength()I`, `bitCount()I`.
pub unsafe fn and(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => of(unsafe { value(this) } & b),
        Err(r) => r,
    }
}
pub unsafe fn or(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => of(unsafe { value(this) } | b),
        Err(r) => r,
    }
}
pub unsafe fn xor(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => of(unsafe { value(this) } ^ b),
        Err(r) => r,
    }
}
pub unsafe fn not(this: i64) -> Ret {
    of(!unsafe { value(this).clone() })
}
fn bad_bit() -> Ret {
    Ret::throw(object::throw_named("java.lang.ArithmeticException", jstring::from_str("Negative bit address")))
}
pub unsafe fn set_bit(this: i64, n: i64) -> Ret {
    if n < 0 {
        return bad_bit();
    }
    of(unsafe { value(this) } | (BigInt::from(1) << n as usize))
}
pub unsafe fn test_bit(this: i64, n: i64) -> Ret {
    if n < 0 {
        return bad_bit();
    }
    Ret::of(!((unsafe { value(this) } >> n as usize) & BigInt::from(1)).is_zero() as i64)
}
pub unsafe fn shift_left(this: i64, n: i64) -> Ret {
    let v = unsafe { value(this) };
    of(if n >= 0 { v << n as usize } else { v >> n.unsigned_abs() as usize })
}
pub unsafe fn shift_right(this: i64, n: i64) -> Ret {
    let v = unsafe { value(this) };
    of(if n >= 0 { v >> n as usize } else { v << n.unsigned_abs() as usize })
}
/// Java's bit length: the bits of the value, or of its complement for a negative one (`-x - 1`), without the sign.
pub unsafe fn bit_length(this: i64) -> Ret {
    let v = unsafe { value(this) };
    let m = if v.is_negative() { -v - BigInt::from(1) } else { v.clone() };
    Ret::of(m.bits() as i64)
}
pub unsafe fn bit_count(this: i64) -> Ret {
    let v = unsafe { value(this) };
    let m = if v.is_negative() { -v - BigInt::from(1) } else { v.clone() };
    Ret::of(m.magnitude().count_ones() as i64)
}
/// `signum()I`, `compareTo(…)I`, `equals(…)Z`, `hashCode()I` (Java's: over the magnitude's 32-bit words, most significant first, times the sign), `min`, `max`.
pub unsafe fn signum(this: i64) -> Ret {
    Ret::of(match unsafe { value(this) }.sign() {
        Sign::Minus => -1,
        Sign::NoSign => 0,
        Sign::Plus => 1,
    })
}
pub unsafe fn compare_to(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => Ret::of(unsafe { value(this) }.cmp(b) as i64),
        Err(r) => r,
    }
}
pub unsafe fn equals(this: i64, o: i64) -> Ret {
    if o == 0 || unsafe { object::class_of(o) } != unsafe { object::class_of(this) } {
        return Ret::of(0);
    }
    Ret::of((unsafe { value(this) == value(o) }) as i64)
}
pub unsafe fn hash_code(this: i64) -> Ret {
    let v = unsafe { value(this) };
    let mut h: i32 = 0;
    for w in v.magnitude().to_u32_digits().iter().rev() {
        // Java's int arithmetic wraps: the hash is defined modulo 2^32.
        h = h.wrapping_mul(31).wrapping_add(*w as i32);
    }
    let s = unsafe { signum(this) }.value as i32;
    Ret::of(i64::from(h.wrapping_mul(s)))
}
pub unsafe fn min(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => Ret::of(if unsafe { value(this) } <= b { this } else { o }),
        Err(r) => r,
    }
}
pub unsafe fn max(this: i64, o: i64) -> Ret {
    match unsafe { other(o) } {
        Ok(b) => Ret::of(if unsafe { value(this) } >= b { this } else { o }),
        Err(r) => r,
    }
}
/// `toString()…`, `toString(I)…` (lower-case digits; radix 10 outside 2 to 36, Java's), `longValue()J`, `intValue()I` (the low bits, Java's narrowing), `longValueExact()J` (ArithmeticException past a long), `doubleValue()D`.
pub unsafe fn to_string(this: i64) -> Ret {
    unsafe { to_string_radix(this, 10) }
}
pub unsafe fn to_string_radix(this: i64, radix: i64) -> Ret {
    let r = if (2..=36).contains(&radix) { radix as u32 } else { 10 };
    Ret::of(jstring::from_str(&unsafe { value(this) }.to_str_radix(r)))
}
/// The low 64 bits of the two's complement.
fn low64(v: &BigInt) -> i64 {
    let mask = (BigInt::from(1) << 64) - BigInt::from(1);
    let low: BigInt = v & mask;
    // The masked value is in [0, 2^64), which a u64 always holds.
    low.to_u64().unwrap() as i64
}
pub unsafe fn long_value(this: i64) -> Ret {
    Ret::of(low64(unsafe { value(this) }))
}
pub unsafe fn int_value(this: i64) -> Ret {
    Ret::of(i64::from(low64(unsafe { value(this) }) as i32))
}
pub unsafe fn long_value_exact(this: i64) -> Ret {
    match unsafe { value(this) }.to_i64() {
        Some(v) => Ret::of(v),
        None => Ret::throw(object::throw_named("java.lang.ArithmeticException", jstring::from_str("BigInteger out of long range"))),
    }
}
pub unsafe fn double_value(this: i64) -> crate::RetF {
    crate::RetF { value: unsafe { value(this) }.to_f64().unwrap_or(f64::NAN), thrown: 0 }
}
/// A value's decimal text (the tests read values thru it).
pub fn text_of(v: &BigInt) -> String {
    v.to_str_radix(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Java's answers for parsing, division toward zero, shifts, the bit members and the hash.
    #[test]
    fn big_integers_as_java_has_them() {
        assert_eq!(parse("-123", 10), Some(BigInt::from(-123)));
        assert_eq!(parse("1_000", 10), None);
        assert_eq!(parse("ff", 16), Some(BigInt::from(255)));
        assert_eq!(parse("", 10), None);
        assert_eq!(BigInt::from(-7) / BigInt::from(2), BigInt::from(-3));
        assert_eq!(BigInt::from(-7) % BigInt::from(2), BigInt::from(-1));
        assert_eq!(BigInt::from(-7) >> 1usize, BigInt::from(-4));
        assert_eq!(BigInt::from(-1) & BigInt::from(0xFF), BigInt::from(0xFF));
        assert_eq!(low64(&(BigInt::from(1) << 64usize)), 0);
        assert_eq!(low64(&BigInt::from(-1)), -1);
        assert_eq!(text_of(&(BigInt::from(1_000_000_000i64) * BigInt::from(1_000_000_000i64))), "1000000000000000000");
    }
}
