//! The NEON types and intrinsics that payloads/display names, written in plain portable Rust.
//! Every name, signature and meaning is Arm's as `core::arch::aarch64` gives it, so `use ferros_neon::*;` stands where `use core::arch::aarch64::*;` stands.
//! A vector is a wrapper over a plain array with lane 0 first, as a little-endian aarch64 lays a register out in memory, so a reinterpret is a reinterpretation of the bytes.
//! Modular lane arithmetic is done in a wider type and cut back with `as`, which is the instruction's own wrap and needs no wrapping call.
//! A saturating instruction saturates here because that is the instruction's meaning, and each such place carries a WHY line.
#![no_std]
#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)]

use core::array::from_fn;

/// Sixteen lanes of u8, a whole 128-bit register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct uint8x16_t(pub [u8; 16]);

/// Eight lanes of u8, the low half of a register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(8))]
pub struct uint8x8_t(pub [u8; 8]);

/// Eight lanes of u16, a whole 128-bit register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct uint16x8_t(pub [u16; 8]);

/// Four lanes of u16, the low half of a register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(8))]
pub struct uint16x4_t(pub [u16; 4]);

/// Four lanes of u32, a whole 128-bit register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct uint32x4_t(pub [u32; 4]);

/// Eight lanes of i16, a whole 128-bit register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct int16x8_t(pub [i16; 8]);

/// Four lanes of f32, a whole 128-bit register.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct float32x4_t(pub [f32; 4]);

/// Two registers of sixteen u8 lanes, a 32-byte table.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct uint8x16x2_t(pub uint8x16_t, pub uint8x16_t);

/// Four registers of sixteen u8 lanes, a 64-byte table.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct uint8x16x4_t(pub uint8x16_t, pub uint8x16_t, pub uint8x16_t, pub uint8x16_t);

/// Four registers of eight u16 lanes, one register a channel.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct uint16x8x4_t(pub uint16x8_t, pub uint16x8_t, pub uint16x8_t, pub uint16x8_t);

// Splats.

/// Every lane is `v`.
#[inline(always)]
pub fn vdupq_n_u8(v: u8) -> uint8x16_t {
    uint8x16_t([v; 16])
}

/// Every lane is `v`.
#[inline(always)]
pub fn vdupq_n_u16(v: u16) -> uint16x8_t {
    uint16x8_t([v; 8])
}

/// Every lane is `v`.
#[inline(always)]
pub fn vdupq_n_u32(v: u32) -> uint32x4_t {
    uint32x4_t([v; 4])
}

/// Every lane is `v`.
#[inline(always)]
pub fn vdupq_n_f32(v: f32) -> float32x4_t {
    float32x4_t([v; 4])
}

// Loads and stores thru raw pointers, which may be unaligned.

/// Sixteen bytes from `p`.
#[inline(always)]
pub unsafe fn vld1q_u8(p: *const u8) -> uint8x16_t {
    uint8x16_t((p as *const [u8; 16]).read_unaligned())
}

/// Thirty-two bytes from `p`, the first sixteen in `.0`.
#[inline(always)]
pub unsafe fn vld1q_u8_x2(p: *const u8) -> uint8x16x2_t {
    uint8x16x2_t(vld1q_u8(p), vld1q_u8(p.add(16)))
}

/// Sixty-four bytes from `p`, the first sixteen in `.0`.
#[inline(always)]
pub unsafe fn vld1q_u8_x4(p: *const u8) -> uint8x16x4_t {
    uint8x16x4_t(vld1q_u8(p), vld1q_u8(p.add(16)), vld1q_u8(p.add(32)), vld1q_u8(p.add(48)))
}

/// Eight u16 from `p`.
#[inline(always)]
pub unsafe fn vld1q_u16(p: *const u16) -> uint16x8_t {
    uint16x8_t((p as *const [u16; 8]).read_unaligned())
}

/// Four f32 from `p`.
#[inline(always)]
pub unsafe fn vld1q_f32(p: *const f32) -> float32x4_t {
    float32x4_t((p as *const [f32; 4]).read_unaligned())
}

/// Eight u16 to `p`.
#[inline(always)]
pub unsafe fn vst1q_u16(p: *mut u16, v: uint16x8_t) {
    (p as *mut [u16; 8]).write_unaligned(v.0)
}

/// Thirty-two u16 from `p`, de-interleaved: element `4 * i + c` of memory is lane `i` of channel `c`.
#[inline(always)]
pub unsafe fn vld4q_u16(p: *const u16) -> uint16x8x4_t {
    let m = (p as *const [u16; 32]).read_unaligned();
    uint16x8x4_t(uint16x8_t(from_fn(|i| m[4 * i])), uint16x8_t(from_fn(|i| m[4 * i + 1])), uint16x8_t(from_fn(|i| m[4 * i + 2])), uint16x8_t(from_fn(|i| m[4 * i + 3])))
}

/// Thirty-two u16 to `p`, interleaved: lane `i` of channel `c` is element `4 * i + c` of memory.
#[inline(always)]
pub unsafe fn vst4q_u16(p: *mut u16, v: uint16x8x4_t) {
    let c = [v.0 .0, v.1 .0, v.2 .0, v.3 .0];
    let m: [u16; 32] = from_fn(|j| c[j & 3][j >> 2]);
    (p as *mut [u16; 32]).write_unaligned(m)
}

// Reinterprets: the same sixteen bytes read as another lane type, lane 0 at the lowest address.

/// The bytes of eight u16 lanes as sixteen u8 lanes, low byte first.
#[inline(always)]
pub fn vreinterpretq_u8_u16(a: uint16x8_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| (a.0[i >> 1] >> ((i & 1) << 3)) as u8))
}

/// Sixteen u8 lanes as eight u16 lanes, the even byte low.
#[inline(always)]
pub fn vreinterpretq_u16_u8(a: uint8x16_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[2 * i] as u16 | (a.0[2 * i + 1] as u16) << 8))
}

/// Each u16 lane's bits as an i16.
#[inline(always)]
pub fn vreinterpretq_s16_u16(a: uint16x8_t) -> int16x8_t {
    int16x8_t(from_fn(|i| a.0[i] as i16))
}

/// Each i16 lane's bits as a u16.
#[inline(always)]
pub fn vreinterpretq_u16_s16(a: int16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i] as u16))
}

// Halves, lanes and widening moves.

/// Lanes 0 to 7.
#[inline(always)]
pub fn vget_low_u8(a: uint8x16_t) -> uint8x8_t {
    uint8x8_t(from_fn(|i| a.0[i]))
}

/// Lanes 0 to 3.
#[inline(always)]
pub fn vget_low_u16(a: uint16x8_t) -> uint16x4_t {
    uint16x4_t(from_fn(|i| a.0[i]))
}

/// `b` with lane `LANE` replaced by `a`.
#[inline(always)]
pub fn vsetq_lane_f32<const LANE: i32>(a: f32, b: float32x4_t) -> float32x4_t {
    const { assert!(LANE >= 0 && LANE < 4) };
    let mut r = b;
    r.0[LANE as usize] = a;
    r
}

/// `b` with lane `LANE` replaced by `a`.
#[inline(always)]
pub fn vsetq_lane_u16<const LANE: i32>(a: u16, b: uint16x8_t) -> uint16x8_t {
    const { assert!(LANE >= 0 && LANE < 8) };
    let mut r = b;
    r.0[LANE as usize] = a;
    r
}

/// Each u8 lane zero-extended to u16.
#[inline(always)]
pub fn vmovl_u8(a: uint8x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i] as u16))
}

/// Lanes 8 to 15 zero-extended to u16.
#[inline(always)]
pub fn vmovl_high_u8(a: uint8x16_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i + 8] as u16))
}

/// Each u16 lane zero-extended to u32.
#[inline(always)]
pub fn vmovl_u16(a: uint16x4_t) -> uint32x4_t {
    uint32x4_t(from_fn(|i| a.0[i] as u32))
}

/// Lanes 4 to 7 zero-extended to u32.
#[inline(always)]
pub fn vmovl_high_u16(a: uint16x8_t) -> uint32x4_t {
    uint32x4_t(from_fn(|i| a.0[i + 4] as u32))
}

// Bitwise.

/// `a & b`.
#[inline(always)]
pub fn vandq_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| a.0[i] & b.0[i]))
}

/// `a ^ b`.
#[inline(always)]
pub fn veorq_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| a.0[i] ^ b.0[i]))
}

/// `a & b`.
#[inline(always)]
pub fn vandq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i] & b.0[i]))
}

/// `a | b`.
#[inline(always)]
pub fn vorrq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i] | b.0[i]))
}

/// `a & !b`: the bits of `a` that `b` does not clear.
#[inline(always)]
pub fn vbicq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i] & !b.0[i]))
}

/// A bitwise select: `b`'s bit where the mask's is set, `c`'s where it is clear.
#[inline(always)]
pub fn vbslq_u16(mask: uint16x8_t, b: uint16x8_t, c: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| (mask.0[i] & b.0[i]) | (!mask.0[i] & c.0[i])))
}

/// All ones in a lane where `a & b` is not zero, else zero.
#[inline(always)]
pub fn vtstq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| if a.0[i] & b.0[i] != 0 { 0xFFFF } else { 0 }))
}

// Integer arithmetic.

/// `a + b` modulo 2^8.
#[inline(always)]
pub fn vaddq_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| (a.0[i] as u16 + b.0[i] as u16) as u8))
}

/// `a + b` modulo 2^16.
#[inline(always)]
pub fn vaddq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| (a.0[i] as u32 + b.0[i] as u32) as u16))
}

/// `a + b` modulo 2^32.
#[inline(always)]
pub fn vaddq_u32(a: uint32x4_t, b: uint32x4_t) -> uint32x4_t {
    uint32x4_t(from_fn(|i| (a.0[i] as u64 + b.0[i] as u64) as u32))
}

/// `a - b` modulo 2^16.
#[inline(always)]
pub fn vsubq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| (a.0[i] as i32 - b.0[i] as i32) as u16))
}

/// `a + b`, a sum past 2^16 - 1 giving 2^16 - 1.
#[inline(always)]
pub fn vqaddq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    // WHY: UQADD saturates by definition, so the ceiling is the instruction's meaning and no guard.
    uint16x8_t(from_fn(|i| {
        let s = a.0[i] as u32 + b.0[i] as u32;
        if s > 0xFFFF { 0xFFFF } else { s as u16 }
    }))
}

/// `a - b`, a difference below zero giving zero.
#[inline(always)]
pub fn vqsubq_u16(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    // WHY: UQSUB saturates by definition, so the floor is the instruction's meaning and no guard.
    uint16x8_t(from_fn(|i| if a.0[i] > b.0[i] { a.0[i] - b.0[i] } else { 0 }))
}

/// The largest of the eight lanes.
#[inline(always)]
pub fn vmaxvq_u16(a: uint16x8_t) -> u16 {
    // WHY: UMAXV is the maximum across the lanes by definition.
    let mut m = a.0[0];
    let mut i = 1;
    while i < 8 {
        if a.0[i] > m {
            m = a.0[i];
        }
        i += 1;
    }
    m
}

/// The full 16-bit products of the u8 lanes.
#[inline(always)]
pub fn vmull_u8(a: uint8x8_t, b: uint8x8_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i] as u16 * b.0[i] as u16))
}

/// The full 16-bit products of lanes 8 to 15.
#[inline(always)]
pub fn vmull_high_u8(a: uint8x16_t, b: uint8x16_t) -> uint16x8_t {
    uint16x8_t(from_fn(|i| a.0[i + 8] as u16 * b.0[i + 8] as u16))
}

/// The full 32-bit products of the u16 lanes.
#[inline(always)]
pub fn vmull_u16(a: uint16x4_t, b: uint16x4_t) -> uint32x4_t {
    uint32x4_t(from_fn(|i| a.0[i] as u32 * b.0[i] as u32))
}

/// The full 32-bit products of lanes 4 to 7.
#[inline(always)]
pub fn vmull_high_u16(a: uint16x8_t, b: uint16x8_t) -> uint32x4_t {
    uint32x4_t(from_fn(|i| a.0[i + 4] as u32 * b.0[i + 4] as u32))
}

// Shifts by a constant, each done in a wider type so a shift by the lane's whole width is defined as Arm defines it.

/// `a >> N` for N from 1 to 8.
#[inline(always)]
pub fn vshrq_n_u8<const N: i32>(a: uint8x16_t) -> uint8x16_t {
    const { assert!(N >= 1 && N <= 8) };
    uint8x16_t(from_fn(|i| (a.0[i] as u16 >> N) as u8))
}

/// `a >> N` for N from 1 to 16.
#[inline(always)]
pub fn vshrq_n_u16<const N: i32>(a: uint16x8_t) -> uint16x8_t {
    const { assert!(N >= 1 && N <= 16) };
    uint16x8_t(from_fn(|i| (a.0[i] as u32 >> N) as u16))
}

/// `a >> N` keeping the sign, for N from 1 to 16.
#[inline(always)]
pub fn vshrq_n_s16<const N: i32>(a: int16x8_t) -> int16x8_t {
    const { assert!(N >= 1 && N <= 16) };
    int16x8_t(from_fn(|i| (a.0[i] as i32 >> N) as i16))
}

/// `a << N` modulo 2^16, for N from 0 to 15.
#[inline(always)]
pub fn vshlq_n_u16<const N: i32>(a: uint16x8_t) -> uint16x8_t {
    const { assert!(N >= 0 && N <= 15) };
    uint16x8_t(from_fn(|i| ((a.0[i] as u32) << N) as u16))
}

/// `a << N`, a result past 2^16 - 1 giving 2^16 - 1, for N from 0 to 15.
#[inline(always)]
pub fn vqshlq_n_u16<const N: i32>(a: uint16x8_t) -> uint16x8_t {
    const { assert!(N >= 0 && N <= 15) };
    // WHY: UQSHL saturates by definition, so the ceiling is the instruction's meaning and no guard.
    uint16x8_t(from_fn(|i| {
        let s = (a.0[i] as u32) << N;
        if s > 0xFFFF { 0xFFFF } else { s as u16 }
    }))
}

/// Shift left and insert: `b << N` with the low N bits kept from `a`, for N from 0 to 7.
#[inline(always)]
pub fn vsliq_n_u8<const N: i32>(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    const { assert!(N >= 0 && N <= 7) };
    let keep = ((1u16 << N) - 1) as u8;
    uint8x16_t(from_fn(|i| (((b.0[i] as u16) << N) as u8) | (a.0[i] & keep)))
}

/// `a + ((b + 2^(N-1)) >> N)` modulo 2^16, the shift rounding half up, for N from 1 to 16.
#[inline(always)]
pub fn vrsraq_n_u16<const N: i32>(a: uint16x8_t, b: uint16x8_t) -> uint16x8_t {
    const { assert!(N >= 1 && N <= 16) };
    uint16x8_t(from_fn(|i| (a.0[i] as u32 + ((b.0[i] as u32 + (1u32 << (N - 1))) >> N)) as u16))
}

/// The low 16 bits of `a >> N`, for N from 1 to 16.
#[inline(always)]
pub fn vshrn_n_u32<const N: i32>(a: uint32x4_t) -> uint16x4_t {
    const { assert!(N >= 1 && N <= 16) };
    uint16x4_t(from_fn(|i| (a.0[i] >> N) as u16))
}

/// `a` in lanes 0 to 3 and the low 16 bits of `b >> N` in lanes 4 to 7.
#[inline(always)]
pub fn vshrn_high_n_u32<const N: i32>(a: uint16x4_t, b: uint32x4_t) -> uint16x8_t {
    const { assert!(N >= 1 && N <= 16) };
    uint16x8_t(from_fn(|i| if i < 4 { a.0[i] } else { (b.0[i - 4] >> N) as u16 }))
}

/// The low 16 bits of `(a + 2^(N-1)) >> N`, the sum kept whole, for N from 1 to 16.
#[inline(always)]
pub fn vrshrn_n_u32<const N: i32>(a: uint32x4_t) -> uint16x4_t {
    const { assert!(N >= 1 && N <= 16) };
    uint16x4_t(from_fn(|i| ((a.0[i] as u64 + (1u64 << (N - 1))) >> N) as u16))
}

/// `a` in lanes 0 to 3 and the rounded narrowing shift of `b` in lanes 4 to 7.
#[inline(always)]
pub fn vrshrn_high_n_u32<const N: i32>(a: uint16x4_t, b: uint32x4_t) -> uint16x8_t {
    const { assert!(N >= 1 && N <= 16) };
    uint16x8_t(from_fn(|i| if i < 4 { a.0[i] } else { ((b.0[i - 4] as u64 + (1u64 << (N - 1))) >> N) as u16 }))
}

/// `a >> N` narrowed to u8, a result past 255 giving 255, for N from 1 to 8.
#[inline(always)]
pub fn vqshrn_n_u16<const N: i32>(a: uint16x8_t) -> uint8x8_t {
    const { assert!(N >= 1 && N <= 8) };
    uint8x8_t(from_fn(|i| qnarrow(a.0[i] >> N)))
}

/// `a` in lanes 0 to 7 and the saturating narrowing shift of `b` in lanes 8 to 15.
#[inline(always)]
pub fn vqshrn_high_n_u16<const N: i32>(a: uint8x8_t, b: uint16x8_t) -> uint8x16_t {
    const { assert!(N >= 1 && N <= 8) };
    uint8x16_t(from_fn(|i| if i < 8 { a.0[i] } else { qnarrow(b.0[i - 8] >> N) }))
}

/// A u16 narrowed to u8 with saturation.
#[inline(always)]
fn qnarrow(s: u16) -> u8 {
    // WHY: UQSHRN saturates by definition, so the ceiling is the instruction's meaning and no guard.
    if s > 0xFF { 0xFF } else { s as u8 }
}

// Table lookups and permutes.

/// Lane `i` is `t[idx[i]]`, or zero where `idx[i]` is 16 or more.
#[inline(always)]
pub fn vqtbl1q_u8(t: uint8x16_t, idx: uint8x16_t) -> uint8x16_t {
    // WHY: TBL gives zero for an index past the table by definition, so the test is the instruction's meaning.
    uint8x16_t(from_fn(|i| if idx.0[i] < 16 { t.0[idx.0[i] as usize] } else { 0 }))
}

/// Lane `i` is byte `idx[i]` of the 32-byte table, or zero where `idx[i]` is 32 or more.
#[inline(always)]
pub fn vqtbl2q_u8(t: uint8x16x2_t, idx: uint8x16_t) -> uint8x16_t {
    let r = [t.0 .0, t.1 .0];
    // WHY: TBL gives zero for an index past the table by definition, so the test is the instruction's meaning.
    uint8x16_t(from_fn(|i| if idx.0[i] < 32 { r[(idx.0[i] >> 4) as usize][(idx.0[i] & 15) as usize] } else { 0 }))
}

/// Lane `i` is byte `idx[i]` of the 64-byte table, or zero where `idx[i]` is 64 or more.
#[inline(always)]
pub fn vqtbl4q_u8(t: uint8x16x4_t, idx: uint8x16_t) -> uint8x16_t {
    let r = [t.0 .0, t.1 .0, t.2 .0, t.3 .0];
    // WHY: TBL gives zero for an index past the table by definition, so the test is the instruction's meaning.
    uint8x16_t(from_fn(|i| if idx.0[i] < 64 { r[(idx.0[i] >> 4) as usize][(idx.0[i] & 15) as usize] } else { 0 }))
}

/// The even lanes of `a`, then the even lanes of `b`.
#[inline(always)]
pub fn vuzp1q_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| if i < 8 { a.0[2 * i] } else { b.0[2 * (i - 8)] }))
}

/// The odd lanes of `a`, then the odd lanes of `b`.
#[inline(always)]
pub fn vuzp2q_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| if i < 8 { a.0[2 * i + 1] } else { b.0[2 * (i - 8) + 1] }))
}

/// The low halves interleaved: a0, b0, a1, b1, up to a7, b7.
#[inline(always)]
pub fn vzip1q_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| if i & 1 == 0 { a.0[i >> 1] } else { b.0[i >> 1] }))
}

/// The high halves interleaved: a8, b8, a9, b9, up to a15, b15.
#[inline(always)]
pub fn vzip2q_u8(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    uint8x16_t(from_fn(|i| if i & 1 == 0 { a.0[8 + (i >> 1)] } else { b.0[8 + (i >> 1)] }))
}

// Floating point.
// A NaN result's payload may differ from the device's, every other result is the IEEE one the instruction gives.

/// `a + b`.
#[inline(always)]
pub fn vaddq_f32(a: float32x4_t, b: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| a.0[i] + b.0[i]))
}

/// `a * b`.
#[inline(always)]
pub fn vmulq_f32(a: float32x4_t, b: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| a.0[i] * b.0[i]))
}

/// `a * b` with `b` in every lane.
#[inline(always)]
pub fn vmulq_n_f32(a: float32x4_t, b: f32) -> float32x4_t {
    float32x4_t(from_fn(|i| a.0[i] * b))
}

/// `a * b[LANE]` in every lane.
#[inline(always)]
pub fn vmulq_laneq_f32<const LANE: i32>(a: float32x4_t, b: float32x4_t) -> float32x4_t {
    const { assert!(LANE >= 0 && LANE < 4) };
    let k = b.0[LANE as usize];
    float32x4_t(from_fn(|i| a.0[i] * k))
}

/// `a / b`.
#[inline(always)]
pub fn vdivq_f32(a: float32x4_t, b: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| a.0[i] / b.0[i]))
}

/// `a + b * c` with one rounding.
#[inline(always)]
pub fn vfmaq_f32(a: float32x4_t, b: float32x4_t, c: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| libm::fmaf(b.0[i], c.0[i], a.0[i])))
}

/// The square root, correctly rounded.
#[inline(always)]
pub fn vsqrtq_f32(a: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| libm::sqrtf(a.0[i])))
}

/// The larger lane as FMAX gives it: a NaN if either is a NaN, and +0 over -0.
#[inline(always)]
pub fn vmaxq_f32(a: float32x4_t, b: float32x4_t) -> float32x4_t {
    // WHY: FMAX is the maximum by definition, spelt out so a NaN and the zeros' signs come out as the instruction's.
    float32x4_t(from_fn(|i| {
        let (x, y) = (a.0[i], b.0[i]);
        if x != x || y != y {
            f32::NAN
        } else if x > y {
            x
        } else if y > x {
            y
        } else {
            // Equal lanes have equal bits unless they are zeros of two signs, where the AND leaves +0.
            f32::from_bits(x.to_bits() & y.to_bits())
        }
    }))
}

/// Each u32 lane as the nearest f32, ties to even.
#[inline(always)]
pub fn vcvtq_f32_u32(a: uint32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| a.0[i] as f32))
}

/// The reciprocal estimate, given here as the correctly rounded `1 / a`.
/// FRECPE's own estimate is good to about 8 bits, so this is at least as accurate, and the display's callers refine it with Newton steps thru `vrecpsq_f32` either way.
/// The low bits therefore differ from the device's, as they would between any two estimates.
#[inline(always)]
pub fn vrecpeq_f32(a: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| 1. / a.0[i]))
}

/// The Newton step's factor `2 - a * b` with one rounding, and 2 where one is zero and the other infinite, as FRECPS gives.
#[inline(always)]
pub fn vrecpsq_f32(a: float32x4_t, b: float32x4_t) -> float32x4_t {
    float32x4_t(from_fn(|i| {
        let (x, y) = (a.0[i], b.0[i]);
        if (x == 0. && y.is_infinite()) || (y == 0. && x.is_infinite()) {
            2.
        } else {
            libm::fmaf(-x, y, 2.)
        }
    }))
}

/// `vst4q_u8`: sixteen lanes of four byte planes, interleaved a, b, c, d into 64 bytes (the display's `st4` blocks).
///
/// # Safety
/// `p` must be valid for 64 bytes of writes.
#[inline(always)]
pub unsafe fn vst4q_u8(p: *mut u8, v: uint8x16x4_t) {
    for i in 0..16 {
        unsafe {
            p.add(4 * i).write(v.0 .0[i]);
            p.add(4 * i + 1).write(v.1 .0[i]);
            p.add(4 * i + 2).write(v.2 .0[i]);
            p.add(4 * i + 3).write(v.3 .0[i]);
        }
    }
}

pub mod half;

#[cfg(test)]
mod tests;
