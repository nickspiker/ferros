//! The present stage (owner, 2026-12-04: "Cool. Build it!"; COMPOSITOR.md "The present"): the finished canvas, composed front to back in working values, turned into the panel's codes once a frame.
//!
//! The canvas holds g2t codes (bake.rs, the display's own bake, now the identity): each channel 2^16 · tanh(v) of its working value v (VSF RGB, gamma 2, white 1), premultiplied over black, the fourth lane the canvas's α or a surface's flags.
//! A canvas code c goes to the panel in four steps, all here and nowhere else:
//! - the roll-off: its light tanh²(k · atanh(c / 2^16)), k = atanh(√(white / peak)), white at its share of the panel's E peak (`light`, a table a white);
//! - the matrix: the ODT (odt.rs, the panel's primaries) after the room's adaptation (ambient.rs, a von Kries 3 by 3 in cone space), one 3 by 3 (`Set::m`);
//! - the panel's power law: its code, p^(1/γ) of the panel's top (`neon::Odt`'s code tables on NEON, `code16` on the GPU);
//! - the dither (neon.rs `present_pack`, the four phases' blue noise), unchanged.
//! Two sets live side by side: the room's (every pixel) and the absolute windows' (ferros_sys `window::ABSOLUTE`: the ODT alone at the person's set stop, on the panel setting the room's white chose), chosen per pixel by the window it shows.
//! A change of the brightness, the white preference or the room's light is a new set, taken by the next composed frame; nothing is baked again anywhere (no rebake, no `EV_BAKE`), the phases are owed the whole screen and presented again.
//!
//! Each set is double-buffered: the one in use, and the one the next change is built in; a reader takes the pair for one row (`now`) and never holds it across a change, which only the render thread makes, between its passes.

use crate::neon;
use crate::odt;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// One white's and one matrix's present.
pub struct Set {
    /// Each canvas code's light (f16 bits, the E peak at 2^14, as neon.rs `bake16_lights` takes it): tanh²(k · atanh(c / 2^16)) · 2^14, every code.
    pub light: *const u16,
    /// The matrix and the panel's code as NEON's tables (`neon::Odt`: c0 and c1 the matrix as E's gains and K, the nudge and scale tables the code); its light lanes are unused (the light comes from `light`).
    pub odt: neon::Odt,
    /// The roll-off's gain (for `Light::Clip`, the gain whose white share is its scale: the degauss's reference).
    pub k: f32,
    /// How the light was made (`Light`).
    pub how: Light,
    /// Panel rows by VSF columns: the ODT after the adaptation.
    pub m: [[f32; 3]; 3],
}

/// A set's light from a canvas code's working value v (atanh of the code over 2^16; gamma 2, white 1), as a share of the panel's E peak.
#[derive(Clone, Copy, PartialEq)]
pub enum Light {
    /// The roll-off (absolute and colour): tanh²(k · v), white at its share of the peak, the highlights above it rolled into the headroom.
    Tanh(f32),
    /// No headroom (relative; owner, 2026-12-04: "Should be no highlight headroom either"): s · v², white at s of the E peak (one over the white's brightest panel channel where the panel reaches the room's white, so that channel is at full code; less below the panel's dimmest), held at white's: values above white clip.
    Clip(f32),
}

/// The two sets a row is presented with.
#[derive(Clone, Copy)]
pub struct Pair {
    pub room: &'static Set,
    pub abs: &'static Set,
}

/// Slots 0 and 1 the room's, 2 and 3 the absolute windows'; each pair the one in use and the one the next change is built in.
static mut SETS: [Option<Set>; 4] = [None, None, None, None];
/// Each slot's light table (2^16 u16 each, allocated at `init` for the process).
static mut LIGHTS: [usize; 4] = [0; 4];
/// atanh(c / 2^16) for every canvas code (f32), made once: a new white's table is then one tanh a code.
static mut ATANH: usize = 0;
/// The panel's code by a light's f16 bits (the GPU's, `code16`), made once: the gamma does not change.
static mut CODE16: usize = 0;
static ROOM: AtomicUsize = AtomicUsize::new(0);
static ABS: AtomicUsize = AtomicUsize::new(2);
/// Whether the absolute windows have a set of their own (the white preference not absolute); else they take the room's, which is then theirs.
static ABS_ON: AtomicBool = AtomicBool::new(false);
/// Counts every change: the GPU copies the tables and matrices again when it moved (gpu.rs `present_update`).
static GEN: AtomicU32 = AtomicU32::new(0);

/// The baked code at the panel's top (bake.rs `TOP`): Q16 of the 8-bit link's top code, `b >> 8` the code.
const TOP: f32 = 65472.;

/// The tables allocated and the fixed ones made: before the first `set`, at the render thread's start.
pub fn init() {
    unsafe {
        for k in 0..4 {
            LIGHTS[k] = alloc::vec![0u16; 1 << 16].leak().as_mut_ptr() as usize;
        }
        let a = alloc::vec![0f32; 1 << 16].leak();
        for (c, e) in a.iter_mut().enumerate() {
            *e = libm::atanh(c as f64 * (1. / 65536.)) as f32;
        }
        ATANH = a.as_ptr() as usize;
        let gm = 1. / odt::panel_gamma();
        let t = alloc::vec![0u16; 1 << 16].leak();
        for (h, e) in t.iter_mut().enumerate() {
            let ex = h >> 10 & 31;
            // As NEON's code tables (`neon::Odt`): a negative light (the sign bit, a channel out of the panel's gamut) and a subnormal one (exponent 0, under 2^-28 of the peak) code 0; infinity and NaN (exponent 31) the top.
            *e = if h & 0x8000 != 0 || ex == 0 {
                0
            } else if ex == 31 {
                0xFFFF
            } else {
                let p = f16_to_f32(h as u16) * (1. / 16384.);
                // The cast holds a light past the peak at the field's top, as NEON's saturating shift does.
                (odt::pow(p, gm) * TOP + 0.5) as u16
            };
        }
        CODE16 = t.as_ptr() as usize;
    }
}

/// An f16's bits to an f32, by the cores' own convert.
fn f16_to_f32(h: u16) -> f32 {
    let r: f32;
    unsafe { core::arch::asm!("fmov {t:h}, {h:w}", "fcvt {r:s}, {t:h}", h = in(reg) h as u32, t = out(vreg) _, r = out(vreg) r, options(pure, nomem, nostack)) };
    r
}

/// Slot `s` built for light `how` and matrix `m`; its light table made again only when its light is not `how` already (a change of the white point alone keeps the white: only the matrix moves).
unsafe fn build(s: usize, how: Light, m: [[f32; 3]; 3]) {
    unsafe {
        let slot = &mut (*(&raw mut SETS))[s];
        let same = slot.as_ref().is_some_and(|o| o.how == how);
        let k = match how {
            Light::Tanh(k) => k,
            Light::Clip(sc) => odt::roll_off(sc, 1.),
        };
        if !same {
            let light = core::slice::from_raw_parts_mut(LIGHTS[s] as *mut u16, 1 << 16);
            let a = core::slice::from_raw_parts(ATANH as *const f32, 1 << 16);
            for (e, &at) in light.iter_mut().zip(a) {
                let l = match how {
                    Light::Tanh(k) => {
                        let t = libm::tanhf(k * at);
                        t * t
                    }
                    // WHY the min: the owner's rule, values above white clip at white (no headroom in relative).
                    Light::Clip(sc) => sc * (at * at).min(1.),
                };
                *e = odt::f32_to_f16(l * odt::F16_SCALE as f32);
            }
        }
        *slot = Some(Set { light: LIGHTS[s] as *const u16, odt: odt::odt_tables_kmg(k, m, 1. / odt::panel_gamma()), k, how, m });
    }
}

/// A new present: the room's set for gain `k` and matrix `m` (the ODT after the adaptation), and the absolute windows' own (`abs`: their gain and the ODT alone) or None while they take the room's. The render thread's, at start (before anything is presented) and at each change of the brightness, the white preference or the room's light; taken by the next composed frame.
pub fn set(k: Light, m: [[f32; 3]; 3], abs: Option<(f32, [[f32; 3]; 3])>) {
    unsafe {
        let first = (*(&raw const SETS))[0].is_none();
        let s = if first { 0 } else { ROOM.load(Ordering::Acquire) ^ 1 };
        build(s, k, m);
        match abs {
            Some((ka, ma)) => {
                let a = if (*(&raw const SETS))[2].is_none() { 2 } else { ABS.load(Ordering::Acquire) ^ 1 };
                build(a, Light::Tanh(ka), ma);
                ABS.store(a, Ordering::Release);
                ABS_ON.store(true, Ordering::Release);
            }
            None => ABS_ON.store(false, Ordering::Release),
        }
        ROOM.store(s, Ordering::Release);
        GEN.fetch_add(1, Ordering::AcqRel);
    }
}

/// The room's set and the absolute windows', for one row or one block.
#[inline]
pub fn now() -> Pair {
    // SAFETY: `set` fills a slot before `ROOM` or `ABS` publishes it, and the first `set` runs at start before any reader; a slot is rebuilt only by the second `set` after it, and only the render thread sets, between its passes, while no publish runs.
    unsafe {
        let sets = &*(&raw const SETS);
        let room = sets[ROOM.load(Ordering::Acquire)].as_ref().unwrap_unchecked();
        let abs = if ABS_ON.load(Ordering::Acquire) { sets[ABS.load(Ordering::Acquire)].as_ref().unwrap_unchecked() } else { room };
        Pair { room, abs }
    }
}

/// The present's generation: every `set` moves it.
#[inline]
pub fn generation() -> u32 {
    GEN.load(Ordering::Acquire)
}

impl Set {
    /// The light table (2^16 f16 bits).
    pub fn light(&self) -> &[u16] {
        // SAFETY: `init` allocated 2^16 entries here for the process.
        unsafe { core::slice::from_raw_parts(self.light, 1 << 16) }
    }
}

/// The panel's code by a light's f16 bits (2^16 u16, the E peak's light at 2^14): the GPU's power law, one load a channel.
pub fn code16() -> &'static [u16] {
    // SAFETY: `init` made 2^16 entries here for the process.
    unsafe { core::slice::from_raw_parts(CODE16 as *const u16, 1 << 16) }
}

/// 16 canvas pixels at `src` into the panel's codes at `dst` (which may be `src`), each pixel's fourth lane kept: each channel's light by the room's table (the absolute windows' where bit j of `abs` is set for pixel j), the matrix and the panel's code (neon.rs `bake16_lights`). Sixteen black pixels are black codes without the tables (the deck's black, most of a dark screen).
#[inline(always)]
pub unsafe fn panel16(p: &Pair, src: *const u64, dst: *mut u64, abs: u32) {
    use core::arch::aarch64::*;
    unsafe {
        let v0 = vld4q_u16(src as *const u16);
        let v1 = vld4q_u16((src as *const u16).add(32));
        let any = vorrq_u16(vorrq_u16(vorrq_u16(v0.0, v0.1), v0.2), vorrq_u16(vorrq_u16(v1.0, v1.1), v1.2));
        if vmaxvq_u16(any) == 0 {
            let z = vdupq_n_u16(0);
            vst4q_u16(dst as *mut u16, uint16x8x4_t(z, z, z, v0.3));
            vst4q_u16((dst as *mut u16).add(32), uint16x8x4_t(z, z, z, v1.3));
            return;
        }
        let mut q = [0u16; 48];
        for (i, v) in [v0.0, v1.0, v0.1, v1.1, v0.2, v1.2].into_iter().enumerate() {
            vst1q_u16(q.as_mut_ptr().add(8 * i), v);
        }
        let mut l = [0u16; 48];
        let rl = p.room.light;
        // A canvas code is a u16: every index is inside the table's 2^16 entries.
        if abs == 0 {
            for i in 0..48 {
                l[i] = *rl.add(q[i] as usize);
            }
        } else {
            let al = p.abs.light;
            for i in 0..48 {
                l[i] = *(if abs >> (i & 15) & 1 != 0 { al } else { rl }).add(q[i] as usize);
            }
        }
        let lv = |i: usize| vld1q_u16(l.as_ptr().add(8 * i));
        let ls = [lv(0), lv(1), lv(2), lv(3), lv(4), lv(5)];
        neon::bake16_lights(&p.room.odt, ls, v0.3, v1.3, dst);
        if abs != 0 {
            let mut a = [0u64; 16];
            neon::bake16_lights(&p.abs.odt, ls, v0.3, v1.3, a.as_mut_ptr());
            for j in 0..16 {
                if abs >> j & 1 != 0 {
                    *dst.add(j) = a[j];
                }
            }
        }
    }
}

/// 16 canvas pixels presented into 16 words with thresholds (t0, t1) and the channels' masks: the panel's codes (`panel16`, the room's set alone), then the dither and the pack, bit 48 of a pixel = no dither (neon.rs `present_app16`).
#[inline(always)]
pub unsafe fn app16(p: &Pair, src: *const u64, dst: *mut u32, t0: core::arch::aarch64::uint16x8_t, t1: core::arch::aarch64::uint16x8_t, cm: neon::Chans) {
    unsafe {
        let mut c = [0u64; 16];
        panel16(p, src, c.as_mut_ptr(), 0);
        neon::present_app16(c.as_ptr(), dst, t0, t1, cm);
    }
}

/// As `app16` for 16 canvas pixels whose fourth lane is their α, not flags (the deck's canvas, the wallpaper): every pixel dithered (neon.rs `present16`).
#[inline(always)]
pub unsafe fn canvas16(p: &Pair, src: *const u64, dst: *mut u32, t0: core::arch::aarch64::uint16x8_t, t1: core::arch::aarch64::uint16x8_t, cm: neon::Chans) {
    unsafe {
        let mut c = [0u64; 16];
        panel16(p, src, c.as_mut_ptr(), 0);
        neon::present16(c.as_ptr(), dst, t0, t1, cm);
    }
}

/// 16 pixels' canvas codes as lanes (red, green, blue, two halves of eight each: a flight's spread samples, neon.rs `spread16`) presented into 16 words, every pixel dithered.
#[inline(always)]
pub unsafe fn lanes16(p: &Pair, q: [core::arch::aarch64::uint16x8_t; 6], dst: *mut u32, t0: core::arch::aarch64::uint16x8_t, t1: core::arch::aarch64::uint16x8_t, cm: neon::Chans) {
    use core::arch::aarch64::*;
    unsafe {
        let mut c = [0u64; 16];
        let z = vdupq_n_u16(0);
        vst4q_u16(c.as_mut_ptr() as *mut u16, uint16x8x4_t(q[0], q[2], q[4], z));
        vst4q_u16((c.as_mut_ptr() as *mut u16).add(32), uint16x8x4_t(q[1], q[3], q[5], z));
        panel16(p, c.as_ptr(), c.as_mut_ptr(), 0);
        neon::present16(c.as_ptr(), dst, t0, t1, cm);
    }
}
