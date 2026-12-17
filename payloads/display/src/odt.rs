//! The present stage's ODT: the panel's measured transfer and primaries and the tables `neon::sixteen_canvas` runs on (`odt_tables`). Its own file so the GPU driver builds the same tables for its present-stage kernel and checks it against the NEON path (payloads/gpu, GPU.md "The present stage"); the display includes it as `mod odt`.

use crate::neon;

/// x^p for x > 0, through exp2/log2.
pub fn pow(x: f32, p: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    libm::exp2f(p * libm::log2f(x))
}

/// The panel's measured power law, in 8- and 10-bit codes: husky's HK3 2.19 (to 10-bit code 8; DISPLAY-CALIB.md), akita's AK3B 2.23 (grey 2.220-2.236 from code 32 to 224 at DBV 3175, the i1 Pro, 2026-11-08; docs/AK3B.md).
pub fn panel_gamma() -> f32 {
    if ferros_sys::akita() { 2.23 } else { 2.19 }
}

/// The ODT, VSF RGB → panel linear RGB (`tools/panel-white`, the DBV 3307 readings at gamma 2.19, which gives these digits): the panel's three primaries from the profile's spectra under VSF's observer, the matrix they make inverted; rows are panel R, G, B, columns VSF R, G, B. Absolute (E in is E on the glass), so its row sums are E's gains. Model tier, from one unit (data/pixel-8-pro-calibration/README.md). Applied to every pixel by `neon::Odt` (neon.rs), with no clamp: out-of-gamut channels land at 0 or at the panel's top through the output tables (owner, 2026-10-24); every sRGB colour lands inside, so only colour beyond sRGB ever meets them.
pub const ODT_HUSKY: [[f32; 3]; 3] = [[1.359550, -0.372458, 0.012909], [-0.098444, 0.863965, -0.026116], [0.001826, -0.001101, 0.816481]];
/// akita's AK3B, the same way from its own profile (tools/panel-white, `data/oracle/display/akita-ak3b/profile-0` at DBV 3175, 2026-11-08): its E white needs G 0.7532 and B 0.7965 of R, against husky's 0.7394 and 0.8172.
pub const ODT_AKITA: [[f32; 3]; 3] = [[1.3065, -0.3222, 0.0157], [-0.0987, 0.8829, -0.0309], [0.0018, -0.0024, 0.7971]];
/// This panel's ODT.
pub fn odt() -> [[f32; 3]; 3] {
    if ferros_sys::akita() { ODT_AKITA } else { ODT_HUSKY }
}

/// The ODT's light scale: the E peak at 2^14 in f16, so 2^-28 of the peak is f16's smallest normal.
pub const F16_SCALE: f64 = 16384.0;

/// An f32 to f16 bits, by the cores' own convert (Rust's f16 is unstable).
pub fn f32_to_f16(x: f32) -> u16 {
    #[cfg(target_arch = "aarch64")]
    {
        let h: u32;
        unsafe { core::arch::asm!("fcvt {h:h}, {x:s}", "umov {o:w}, {h:v}.h[0]", h = out(vreg) _, x = in(vreg) x, o = out(reg) h, options(pure, nomem, nostack)) };
        h as u16
    }
    #[cfg(target_arch = "wasm32")]
    ferros_neon::half::from_f32(x)
}

/// The ODT's constants and tables (`neon::Odt`) for a white and the E peak it rolls off into (`build_lut`'s k = atanh(√(white/peak))):
/// - the app light's k/16384 and 2^14;
/// - the output tables: per exponent, twice the code at the octave's foot, 2·16368·2^((e − 29)/2.19) (e = 0: zero and subnormals, under 2^-28 of the peak, code 0; e = 30, 31: past the peak, the most a u16 holds, so the dither saturates); per top six mantissa bits, the nudge (1 + i/64)^(1/2.19) in Q15 and its slope to the next.
/// The GPU driver's (payloads/gpu includes this file, its present kernel checked against them); the display bakes thru `odt_tables_m`.
#[allow(dead_code)]
pub fn odt_tables(white: f32, peak_e: f32) -> neon::Odt {
    odt_tables_m(white, peak_e, odt())
}

/// `odt_tables` with the matrix given (panel rows by VSF columns): the ODT times the room's adaptation (bake.rs, ambient.rs), or the ODT itself. E's gains are its row sums and K the rest, as for the ODT alone: `neon::Odt`'s gains-and-K form holds for any matrix (each row's K sums to its off-gain part, so a grey still gets g∘l).
#[allow(dead_code)]
pub fn odt_tables_m(white: f32, peak_e: f32, o: [[f32; 3]; 3]) -> neon::Odt {
    odt_tables_kmg(roll_off(white, peak_e), o, 1.0 / panel_gamma())
}

/// The roll-off's gain on a working value (white 1) for a white and the E peak it rolls off into: atanh(√(white / peak)), so white lands at its share of the peak.
pub fn roll_off(white: f32, peak_e: f32) -> f32 {
    libm::atanh(libm::sqrt((white / peak_e).min(0.999) as f64)) as f32
}

/// `odt_tables_m` with the roll-off's gain `k`, the matrix `o` and the code's power `gm` (one over the panel's gamma, or 1/2 for the display's own identity bake, bake.rs) given.
pub fn odt_tables_kmg(k: f32, o: [[f32; 3]; 3], gm: f32) -> neon::Odt {
    use crate::simd::*;
    let k = k as f64;
    let h = |x: f64| f32_to_f16(x as f32);
    let nudge = |i: usize| (pow(1.0 + i as f32 / 64.0, gm) * 32768.0 + 0.5) as u32;
    let (mut nudge_hi, mut nudge_lo, mut slope) = ([0u8; 64], [0u8; 64], [0u8; 64]);
    for i in 0..64 {
        let n = nudge(i);
        nudge_hi[i] = (n >> 8) as u8;
        nudge_lo[i] = n as u8;
        slope[i] = (nudge(i + 1) - n) as u8;
    }
    let (mut scale_hi, mut scale_lo) = ([0u8; 32], [0u8; 32]);
    for e in 1..32 {
        let s = if e < 30 { (2.0 * 16368.0 * pow(2.0, (e as f32 - 29.0) * gm) + 0.5) as u32 } else { 65535 };
        scale_hi[e] = (s >> 8) as u8;
        scale_lo[e] = s as u8;
    }
    let eg: [f32; 3] = core::array::from_fn(|r| o[r][0] + o[r][1] + o[r][2]);
    let kk = |r: usize, c: usize| (o[r][c] - if r == c { eg[r] } else { 0.0 }) as f64;
    let c0 = [eg[0] as f64, eg[1] as f64, eg[2] as f64, kk(0, 0), kk(0, 2), kk(1, 0), kk(1, 2), kk(2, 0)].map(h);
    let c1 = [kk(2, 2), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0].map(h);
    let kf = [(k / 16384.0) as f32, F16_SCALE as f32, 0.0, 0.0];
    let hn = [135135.0, 69300.0, 6048.0, 64.0, 135135.0, 249480.0, 50400.0, 1792.0].map(|c: f64| h(c / 135135.0));
    let hk = [k / 2048.0, 256.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0].map(h);
    unsafe {
        neon::Odt {
            nudge_hi: vld1q_u8_x4(nudge_hi.as_ptr()),
            nudge_lo: vld1q_u8_x4(nudge_lo.as_ptr()),
            slope: vld1q_u8_x4(slope.as_ptr()),
            scale_hi: vld1q_u8_x2(scale_hi.as_ptr()),
            scale_lo: vld1q_u8_x2(scale_lo.as_ptr()),
            c0: vld1q_u16(c0.as_ptr()),
            c1: vld1q_u16(c1.as_ptr()),
            k: vld1q_f32(kf.as_ptr()),
            hn: vld1q_u16(hn.as_ptr()),
            hk: vld1q_u16(hk.as_ptr()),
        }
    }
}
