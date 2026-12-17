//! Half precision lanes: what the display's NEON assembly does in f16 (`fmul`, `fmla`, `ucvtf`, `fcvtn`, ...), in plain Rust, for a build with no such instructions.
//!
//! A lane is an f16's bits in a u16, as the vector types hold them.
//! Each operation is done exactly in f64 (two f16 multiply exactly there, and add exactly over their whole range) and rounded once to f16, to nearest with ties to even, as the instruction rounds; a fused multiply-add's sum can pass f64's width by a part far under an f16's last place, and is rounded from there.

use crate::*;

/// An f16's bits as the f64 of the same value.
#[inline(always)]
pub fn value(h: u16) -> f64 {
    let (s, e, m) = (h >> 15, (h >> 10) & 31, (h & 1023) as f64);
    let v = match e {
        // Zero and the subnormals: m steps of 2^-24.
        0 => m * (1. / (1u64 << 24) as f64),
        31 => {
            if m == 0. {
                f64::INFINITY
            } else {
                f64::NAN
            }
        }
        // (1 + m / 2^10) × 2^(e - 15), as one exact product of two exactly held numbers.
        _ => (1024. + m) * f64::from_bits(((e as u64 + 1023 - 25) << 52) as u64),
    };
    if s == 1 {
        -v
    } else {
        v
    }
}

/// An f64 rounded to an f16's bits: to nearest, ties to even; past the largest f16 is infinity, as the instruction gives.
#[inline(always)]
pub fn bits(x: f64) -> u16 {
    let b = x.to_bits();
    let s = ((b >> 48) & 0x8000) as u16;
    let e = ((b >> 52) & 0x7FF) as i64;
    let m = b & ((1 << 52) - 1);
    if e == 0x7FF {
        return s | 0x7C00 | if m != 0 { 0x200 } else { 0 };
    }
    // The f16's exponent field for this value, were it normal.
    let e16 = e - 1023 + 15;
    if e16 >= 31 {
        return s | 0x7C00;
    }
    // The significand with its leading one, and how many of its low bits fall off: 42 for a normal f16, more for a subnormal, which keeps fewer.
    let (sig, drop) = if e16 <= 0 { (m | 1 << 52, 43 - e16) } else { (m | 1 << 52, 42) };
    // Under half the smallest subnormal: zero (an f64 zero or subnormal lands here too, its exponent field 0).
    if drop > 53 {
        return s;
    }
    let (kept, rest, half) = (sig >> drop, sig & ((1u64 << drop) - 1), 1u64 << (drop - 1));
    let up = (rest > half || (rest == half && kept & 1 == 1)) as u64;
    // A normal's kept bits carry the leading one at bit 10, which is the exponent field's lowest step: adding the field less one leaves the bits right, and a carry out of the fraction steps the exponent, up to infinity.
    let r = if e16 <= 0 { kept + up } else { ((e16 as u64 - 1) << 10) + kept + up };
    s | r as u16
}

/// An f32 as f16 bits (`fcvt` to half): the scalar convert.
#[inline(always)]
pub fn from_f32(x: f32) -> u16 {
    bits(x as f64)
}

/// f16 bits as an f32 (`fcvt` from half): exact.
#[inline(always)]
pub fn to_f32(h: u16) -> f32 {
    value(h) as f32
}

#[inline(always)]
fn map2(a: uint16x8_t, b: uint16x8_t, f: impl Fn(f64, f64) -> f64) -> uint16x8_t {
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = bits(f(value(a.0[i]), value(b.0[i])));
    }
    uint16x8_t(o)
}

/// `fmul`, `fadd`, `fsub` on eight f16 lanes.
#[inline(always)]
pub fn mul(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    map2(a, b, |x, y| x * y)
}
#[inline(always)]
pub fn sub(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    map2(a, b, |x, y| x - y)
}

/// `fmla`: acc + a × b, fused.
#[inline(always)]
pub fn mla(acc: uint16x8_t, a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = bits(value(acc.0[i]) + value(a.0[i]) * value(b.0[i]));
    }
    uint16x8_t(o)
}

/// `dup`: lane `i` of `a` in every lane.
#[inline(always)]
pub fn dup(a: uint16x8_t, i: usize) -> uint16x8_t {
    uint16x8_t([a.0[i]; 8])
}

/// `ucvtf #n`: eight u16 as f16, each over 2^n.
#[inline(always)]
pub fn from_fixed(v: uint16x8_t, n: u32) -> uint16x8_t {
    let scale = 1. / (1u64 << n) as f64;
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = bits(v.0[i] as f64 * scale);
    }
    uint16x8_t(o)
}

/// `fcvtzu #n`: eight f16 times 2^n as u16, toward zero; under 0 is 0 and past the top is the top, as the instruction saturates (Rust's float to integer cast does the same).
#[inline(always)]
pub fn to_fixed(v: uint16x8_t, n: u32) -> uint16x8_t {
    let scale = (1u64 << n) as f64;
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = (value(v.0[i]) * scale) as u16;
    }
    uint16x8_t(o)
}

/// `fsqrt` on eight lanes.
#[inline(always)]
pub fn sqrt(a: uint16x8_t) -> uint16x8_t {
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = bits(libm::sqrt(value(a.0[i])));
    }
    uint16x8_t(o)
}

/// `frecpe`: the reciprocal's estimate. Here the reciprocal itself rounded to f16, at least as near as the instruction's eight bits; its callers refine it by a Newton step either way.
#[inline(always)]
pub fn recpe(a: uint16x8_t) -> uint16x8_t {
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = bits(1. / value(a.0[i]));
    }
    uint16x8_t(o)
}

/// `frecps`: 2 - a × b, fused.
#[inline(always)]
pub fn recps(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    map2(a, b, |x, y| 2. - x * y)
}

/// `frsqrte`: the reciprocal root's estimate, here the value itself rounded to f16 (as `recpe`).
#[inline(always)]
pub fn rsqrte(a: uint16x8_t) -> uint16x8_t {
    let mut o = [0u16; 8];
    for i in 0..8 {
        o[i] = bits(1. / libm::sqrt(value(a.0[i])));
    }
    uint16x8_t(o)
}

/// `frsqrts`: (3 - a × b) / 2, fused.
#[inline(always)]
pub fn rsqrts(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    map2(a, b, |x, y| (3. - x * y) * 0.5)
}

/// `fcvtl` and `fcvtl2`: eight f16 lanes as two halves of four f32.
#[inline(always)]
pub fn widen(h: uint16x8_t) -> (float32x4_t, float32x4_t) {
    let f = |i: usize| to_f32(h.0[i]);
    (float32x4_t([f(0), f(1), f(2), f(3)]), float32x4_t([f(4), f(5), f(6), f(7)]))
}

/// `fcvtn` and `fcvtn2`: two halves of four f32 as eight f16 lanes, rounded to nearest.
#[inline(always)]
pub fn narrow(lo: float32x4_t, hi: float32x4_t) -> uint16x8_t {
    let mut o = [0u16; 8];
    for i in 0..4 {
        o[i] = from_f32(lo.0[i]);
        o[4 + i] = from_f32(hi.0[i]);
    }
    uint16x8_t(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every f16 goes to its value and back to its own bits (the NaNs to a NaN), and the halfway cases round to even.
    #[test]
    fn every_half_round_trips() {
        for h in 0..=u16::MAX {
            let v = value(h);
            if v.is_nan() {
                assert!(value(bits(v)).is_nan());
            } else {
                assert_eq!(bits(v), h, "G#{h:X}");
            }
        }
        // 1 + 2^-11 lies halfway between 1 and the next f16: to even, which is 1; with the next odd one it goes up.
        assert_eq!(bits(1. + 1. / 2048.), 0x3C00);
        assert_eq!(bits(1. + 3. / 2048.), 0x3C02);
        // Halfway to the smallest subnormal is zero, just past it the subnormal; the largest f16 and a half step is infinity.
        assert_eq!(bits(1. / (1u64 << 25) as f64), 0);
        assert_eq!(bits(1.0001 / (1u64 << 25) as f64), 1);
        assert_eq!(bits(65520.), 0x7C00);
        assert_eq!(bits(65519.), 0x7BFF);
        assert_eq!(from_f32(-2.5), 0xC100);
        assert_eq!(to_f32(0x3555), 0.33325195);
    }
}
