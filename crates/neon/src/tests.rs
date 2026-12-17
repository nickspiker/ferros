//! Host tests, one family of intrinsics a test, against values worked from Arm's definitions.
use super::*;

fn ramp8(from: u8) -> uint8x16_t {
    uint8x16_t(from_fn(|i| from + i as u8))
}

#[test]
fn layout() {
    assert_eq!(core::mem::size_of::<uint8x16_t>(), 16);
    assert_eq!(core::mem::align_of::<uint16x8_t>(), 16);
    assert_eq!(core::mem::size_of::<uint8x8_t>(), 8);
    assert_eq!(core::mem::size_of::<uint16x4_t>(), 8);
    assert_eq!(core::mem::size_of::<float32x4_t>(), 16);
    assert_eq!(core::mem::size_of::<uint16x8x4_t>(), 64);
    assert_eq!(core::mem::size_of::<uint8x16x2_t>(), 32);
    assert_eq!(core::mem::size_of::<uint8x16x4_t>(), 64);
}

#[test]
fn tables() {
    let t0 = ramp8(100);
    let idx = uint8x16_t([0, 15, 16, 31, 32, 63, 64, 255, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(vqtbl1q_u8(t0, idx).0, [100, 115, 0, 0, 0, 0, 0, 0, 101, 102, 103, 104, 105, 106, 107, 108]);
    let t2 = uint8x16x2_t(ramp8(0), ramp8(16));
    assert_eq!(vqtbl2q_u8(t2, idx).0, [0, 15, 16, 31, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let t4 = uint8x16x4_t(ramp8(0), ramp8(16), ramp8(32), ramp8(48));
    assert_eq!(vqtbl4q_u8(t4, idx).0, [0, 15, 16, 31, 32, 63, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn zips() {
    let (a, b) = (ramp8(0), ramp8(100));
    assert_eq!(vzip1q_u8(a, b).0, [0, 100, 1, 101, 2, 102, 3, 103, 4, 104, 5, 105, 6, 106, 7, 107]);
    assert_eq!(vzip2q_u8(a, b).0, [8, 108, 9, 109, 10, 110, 11, 111, 12, 112, 13, 113, 14, 114, 15, 115]);
    assert_eq!(vuzp1q_u8(a, b).0, [0, 2, 4, 6, 8, 10, 12, 14, 100, 102, 104, 106, 108, 110, 112, 114]);
    assert_eq!(vuzp2q_u8(a, b).0, [1, 3, 5, 7, 9, 11, 13, 15, 101, 103, 105, 107, 109, 111, 113, 115]);
    let (lo, hi) = (vzip1q_u8(a, b), vzip2q_u8(a, b));
    assert_eq!(vuzp1q_u8(lo, hi), a);
    assert_eq!(vuzp2q_u8(lo, hi), b);
}

#[test]
fn loads_and_stores() {
    let mut bytes = [0u8; 80];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = i as u8;
    }
    unsafe {
        // An odd address, so the pointers are unaligned for u16 and f32.
        let p = bytes.as_ptr().add(1);
        assert_eq!(vld1q_u8(p), ramp8(1));
        let x2 = vld1q_u8_x2(p);
        assert_eq!((x2.0, x2.1), (ramp8(1), ramp8(17)));
        let x4 = vld1q_u8_x4(p);
        assert_eq!((x4.0, x4.1, x4.2, x4.3), (ramp8(1), ramp8(17), ramp8(33), ramp8(49)));
        let w = vld1q_u16(p as *const u16);
        assert_eq!(w.0[0], 0x0201);
        assert_eq!(w.0[7], 0x100F);
        let mut out = [0u8; 17];
        vst1q_u16(out.as_mut_ptr().add(1) as *mut u16, w);
        assert_eq!(out[1..17], bytes[1..17]);
        let f = [1.5f32, -2., 0.25, 8.];
        assert_eq!(vld1q_f32(f.as_ptr()).0, f);
    }
}

#[test]
fn ld4_st4() {
    let m: [u16; 32] = from_fn(|i| 1000 + i as u16);
    unsafe {
        let v = vld4q_u16(m.as_ptr());
        assert_eq!(v.0 .0, [1000, 1004, 1008, 1012, 1016, 1020, 1024, 1028]);
        assert_eq!(v.1 .0, [1001, 1005, 1009, 1013, 1017, 1021, 1025, 1029]);
        assert_eq!(v.2 .0[7], 1030);
        assert_eq!(v.3 .0[0], 1003);
        assert_eq!(v.3 .0[7], 1031);
        let mut back = [0u16; 32];
        vst4q_u16(back.as_mut_ptr(), uint16x8x4_t(v.0, v.1, v.2, v.3));
        assert_eq!(back, m);
        let mut odd = [0u8; 65];
        vst4q_u16(odd.as_mut_ptr().add(1) as *mut u16, v);
        assert_eq!(vld4q_u16(odd.as_ptr().add(1) as *const u16), v);
    }
}

#[test]
fn adds_and_subs() {
    let a = uint16x8_t([0, 1, 0xFFFF, 0xFFFE, 0x8000, 5, 0, 0xFFFF]);
    let b = uint16x8_t([0, 0xFFFF, 0xFFFF, 1, 0x8000, 7, 1, 0]);
    assert_eq!(vqaddq_u16(a, b).0, [0, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 12, 1, 0xFFFF]);
    assert_eq!(vqsubq_u16(a, b).0, [0, 0, 0, 0xFFFD, 0, 0, 0, 0xFFFF]);
    assert_eq!(vaddq_u16(a, b).0, [0, 0, 0xFFFE, 0xFFFF, 0, 12, 1, 0xFFFF]);
    assert_eq!(vsubq_u16(a, b).0, [0, 2, 0, 0xFFFD, 0, 0xFFFE, 0xFFFF, 0xFFFF]);
    assert_eq!(vaddq_u8(vdupq_n_u8(200), ramp8(50)).0[0], 250);
    assert_eq!(vaddq_u8(vdupq_n_u8(200), ramp8(50)).0[6], 0);
    assert_eq!(vaddq_u32(vdupq_n_u32(0xFFFF_FFFF), uint32x4_t([0, 1, 2, 3])).0, [0xFFFF_FFFF, 0, 1, 2]);
    assert_eq!(vmaxvq_u16(a), 0xFFFF);
    assert_eq!(vmaxvq_u16(uint16x8_t([3, 9, 2, 9, 0, 1, 8, 4])), 9);
    assert_eq!(vmaxvq_u16(vdupq_n_u16(0)), 0);
    assert_eq!(vmaxvq_u16(uint16x8_t([0, 0, 0, 0, 0, 0, 0, 7])), 7);
}

#[test]
fn widening() {
    let a = uint8x16_t([255, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 255]);
    let b = uint8x16_t([255, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 255]);
    assert_eq!(vmull_u8(vget_low_u8(a), vget_low_u8(b)).0, [65025, 20, 30, 40, 50, 60, 70, 80]);
    assert_eq!(vmull_high_u8(a, b).0, [90, 100, 110, 120, 130, 140, 150, 65025]);
    assert_eq!(vmovl_u8(vget_low_u8(a)).0, [255, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(vmovl_high_u8(a).0, [9, 10, 11, 12, 13, 14, 15, 255]);
    let c = uint16x8_t([0xFFFF, 2, 3, 4, 5, 6, 7, 0xFFFF]);
    let d = uint16x8_t([0xFFFF, 1000, 1000, 1000, 1000, 1000, 1000, 0xFFFF]);
    assert_eq!(vmull_u16(vget_low_u16(c), vget_low_u16(d)).0, [0xFFFE_0001, 2000, 3000, 4000]);
    assert_eq!(vmull_high_u16(c, d).0, [5000, 6000, 7000, 0xFFFE_0001]);
    assert_eq!(vmovl_u16(vget_low_u16(c)).0, [0xFFFF, 2, 3, 4]);
    assert_eq!(vmovl_high_u16(c).0, [5, 6, 7, 0xFFFF]);
}

#[test]
fn shifts() {
    let a = vdupq_n_u8(0xA5);
    let b = vdupq_n_u8(0x3C);
    assert_eq!(vsliq_n_u8::<4>(a, b), vdupq_n_u8(0xC5));
    assert_eq!(vsliq_n_u8::<0>(a, b), b);
    assert_eq!(vsliq_n_u8::<7>(a, vdupq_n_u8(1)), vdupq_n_u8(0xA5));
    assert_eq!(vshrq_n_u8::<4>(a), vdupq_n_u8(0x0A));
    assert_eq!(vshrq_n_u8::<8>(a), vdupq_n_u8(0));
    let w = uint16x8_t([0x8001, 0x4000, 0x3FFF, 0xFFFF, 0, 1, 0x1234, 0x7FFF]);
    assert_eq!(vshrq_n_u16::<1>(w).0, [0x4000, 0x2000, 0x1FFF, 0x7FFF, 0, 0, 0x091A, 0x3FFF]);
    assert_eq!(vshrq_n_u16::<16>(w), vdupq_n_u16(0));
    assert_eq!(vshlq_n_u16::<1>(w).0, [0x0002, 0x8000, 0x7FFE, 0xFFFE, 0, 2, 0x2468, 0xFFFE]);
    assert_eq!(vqshlq_n_u16::<2>(w).0, [0xFFFF, 0xFFFF, 0xFFFC, 0xFFFF, 0, 4, 0x48D0, 0xFFFF]);
    assert_eq!(vshrq_n_s16::<15>(vreinterpretq_s16_u16(w)).0, [-1, 0, 0, -1, 0, 0, 0, 0]);
    assert_eq!(vshrq_n_s16::<16>(vreinterpretq_s16_u16(w)).0, [-1, 0, 0, -1, 0, 0, 0, 0]);
    // The rounding shift: 8 of 16 rounds up, 7 does not, and the sum wraps.
    let acc = uint16x8_t([0, 0, 10, 0xFFFF, 0, 0, 0, 0]);
    let add = uint16x8_t([8, 7, 0xFFFF, 24, 23, 0, 16, 15]);
    assert_eq!(vrsraq_n_u16::<4>(acc, add).0, [1, 0, 10 + 0x1000, 1, 1, 0, 1, 1]);
    assert_eq!(vrsraq_n_u16::<16>(acc, vdupq_n_u16(0x8000)).0, [1, 1, 11, 0, 1, 1, 1, 1]);
}

#[test]
fn narrowing() {
    let lo = uint32x4_t([0x0001_8000, 0x0001_7FFF, 0xFFFF_FFFF, 0x1234_5678]);
    let hi = uint32x4_t([0, 0x8000, 0xFFFF_8000, 0xABCD_0000]);
    assert_eq!(vshrn_n_u32::<16>(lo).0, [1, 1, 0xFFFF, 0x1234]);
    assert_eq!(vshrn_high_n_u32::<16>(vshrn_n_u32::<16>(lo), hi).0, [1, 1, 0xFFFF, 0x1234, 0, 0, 0xFFFF, 0xABCD]);
    assert_eq!(vshrn_n_u32::<14>(lo).0, [6, 5, 0xFFFF, 0x48D1]);
    // The rounded sum is kept whole before the cut, so all ones rounds to 2^16 and narrows to 0.
    assert_eq!(vrshrn_n_u32::<16>(lo).0, [2, 1, 0, 0x1234]);
    assert_eq!(vrshrn_high_n_u32::<16>(vrshrn_n_u32::<16>(lo), hi).0, [2, 1, 0, 0x1234, 0, 1, 0, 0xABCD]);
    let w = uint16x8_t([0, 63, 64, 0x3FC0, 0x3FFF, 0x4000, 0xFFFF, 127]);
    assert_eq!(vqshrn_n_u16::<6>(w).0, [0, 0, 1, 255, 255, 255, 255, 1]);
    let both = vqshrn_high_n_u16::<6>(vqshrn_n_u16::<6>(w), vdupq_n_u16(0x0140));
    assert_eq!(both.0, [0, 0, 1, 255, 255, 255, 255, 1, 5, 5, 5, 5, 5, 5, 5, 5]);
}

#[test]
fn bitwise() {
    let a = uint16x8_t([0xF0F0, 0x00FF, 0, 0xFFFF, 1, 0x8000, 0x1234, 0]);
    let b = uint16x8_t([0x0FF0, 0xFF00, 0xFFFF, 0xFFFF, 1, 0x7FFF, 0x00F0, 0]);
    assert_eq!(vandq_u16(a, b).0, [0x00F0, 0, 0, 0xFFFF, 1, 0, 0x0030, 0]);
    assert_eq!(vorrq_u16(a, b).0, [0xFFF0, 0xFFFF, 0xFFFF, 0xFFFF, 1, 0xFFFF, 0x12F4, 0]);
    assert_eq!(vbicq_u16(a, b).0, [0xF000, 0x00FF, 0, 0, 0, 0x8000, 0x1204, 0]);
    assert_eq!(vtstq_u16(a, b).0, [0xFFFF, 0, 0, 0xFFFF, 0xFFFF, 0, 0xFFFF, 0]);
    let mask = uint16x8_t([0xFFFF, 0, 0xFF00, 0x00FF, 0xFFFF, 0, 0xF0F0, 0]);
    let (x, y) = (vdupq_n_u16(0xAAAA), vdupq_n_u16(0x5555));
    assert_eq!(vbslq_u16(mask, x, y).0, [0xAAAA, 0x5555, 0xAA55, 0x55AA, 0xAAAA, 0x5555, 0xA5A5, 0x5555]);
    assert_eq!(vandq_u8(vdupq_n_u8(0x3C), vdupq_n_u8(0x0F)), vdupq_n_u8(0x0C));
    assert_eq!(veorq_u8(vdupq_n_u8(0x3C), vdupq_n_u8(0x0F)), vdupq_n_u8(0x33));
}

#[test]
fn reinterprets() {
    let w = uint16x8_t([0x0201, 0x0403, 0x0605, 0x0807, 0x0A09, 0x0C0B, 0x0E0D, 0x100F]);
    assert_eq!(vreinterpretq_u8_u16(w), ramp8(1));
    assert_eq!(vreinterpretq_u16_u8(ramp8(1)), w);
    // The lane-wise forms agree with a reinterpretation of the bytes on a little-endian host.
    #[cfg(target_endian = "little")]
    assert_eq!(unsafe { core::mem::transmute::<uint16x8_t, uint8x16_t>(w) }, ramp8(1));
    let s = vreinterpretq_s16_u16(uint16x8_t([0xFFFF, 0x8000, 0x7FFF, 0, 1, 2, 3, 4]));
    assert_eq!(s.0, [-1, -32768, 32767, 0, 1, 2, 3, 4]);
    assert_eq!(vreinterpretq_u16_s16(s).0, [0xFFFF, 0x8000, 0x7FFF, 0, 1, 2, 3, 4]);
}

#[test]
fn lanes() {
    let f = vsetq_lane_f32::<0>(9., vdupq_n_f32(1.));
    assert_eq!(f.0, [9., 1., 1., 1.]);
    assert_eq!(vsetq_lane_f32::<3>(9., vdupq_n_f32(1.)).0, [1., 1., 1., 9.]);
    assert_eq!(vsetq_lane_u16::<0>(7, vdupq_n_u16(1)).0, [7, 1, 1, 1, 1, 1, 1, 1]);
    assert_eq!(vsetq_lane_u16::<7>(7, vdupq_n_u16(1)).0, [1, 1, 1, 1, 1, 1, 1, 7]);
}

#[test]
fn floats() {
    let a = float32x4_t([1., 2., 3., 4.]);
    let b = float32x4_t([0.5, -1., 4., 0.25]);
    assert_eq!(vaddq_f32(a, b).0, [1.5, 1., 7., 4.25]);
    assert_eq!(vmulq_f32(a, b).0, [0.5, -2., 12., 1.]);
    assert_eq!(vmulq_n_f32(a, 2.).0, [2., 4., 6., 8.]);
    assert_eq!(vmulq_laneq_f32::<0>(a, b).0, [0.5, 1., 1.5, 2.]);
    assert_eq!(vmulq_laneq_f32::<1>(a, b).0, [-1., -2., -3., -4.]);
    assert_eq!(vdivq_f32(a, b).0, [2., -2., 0.75, 16.]);
    assert_eq!(vsqrtq_f32(float32x4_t([4., 9., 2., 0.])).0, [2., 3., core::f32::consts::SQRT_2, 0.]);
    assert_eq!(vcvtq_f32_u32(uint32x4_t([0, 1, 0xFFFF_FFFF, 16_777_217])).0, [0., 1., 4_294_967_296., 16_777_216.]);
    let m = vmaxq_f32(float32x4_t([1., -3., 0., f32::NAN]), float32x4_t([2., -4., -0., 1.]));
    assert_eq!(m.0[0], 2.);
    assert_eq!(m.0[1], -3.);
    assert_eq!(m.0[2].to_bits(), 0);
    assert!(m.0[3].is_nan());
    assert_eq!(vmaxq_f32(vdupq_n_f32(-0.), vdupq_n_f32(-0.)).0[0].to_bits(), 0x8000_0000);
}

#[test]
fn fma() {
    assert_eq!(vfmaq_f32(vdupq_n_f32(1.), vdupq_n_f32(2.), vdupq_n_f32(3.)), vdupq_n_f32(7.));
    // One rounding: (1 + e)(1 - e) - 1 is -e^2 exactly when fused, and 0 when the product is rounded first.
    let e = 1. / (1u32 << 23) as f32;
    let r = vfmaq_f32(vdupq_n_f32(-1.), vdupq_n_f32(1. + e), vdupq_n_f32(1. - e));
    assert_eq!(r, vdupq_n_f32(-e * e));
}

#[test]
fn reciprocal() {
    let d = float32x4_t([2., 3., 0.1, 1000.]);
    let x = vrecpeq_f32(d);
    assert_eq!(x.0[0], 0.5);
    // One Newton step, as the display's callers take it, leaves the estimate within a few last places of 1 / d.
    let y = vmulq_f32(x, vrecpsq_f32(d, x));
    for i in 0..4 {
        let want = 1. / d.0[i];
        let off = (y.0[i] - want) / want;
        assert!(off < 1e-6 && off > -1e-6);
    }
    assert_eq!(vrecpsq_f32(vdupq_n_f32(3.), vdupq_n_f32(0.25)), vdupq_n_f32(1.25));
    assert_eq!(vrecpsq_f32(vdupq_n_f32(0.), vdupq_n_f32(f32::INFINITY)), vdupq_n_f32(2.));
    assert_eq!(vrecpsq_f32(vdupq_n_f32(f32::NEG_INFINITY), vdupq_n_f32(0.)), vdupq_n_f32(2.));
    assert_eq!(vrecpeq_f32(vdupq_n_f32(0.)).0[0], f32::INFINITY);
    assert_eq!(vrecpeq_f32(vdupq_n_f32(f32::INFINITY)).0[0], 0.);
}
