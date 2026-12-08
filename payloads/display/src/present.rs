//! The present stage (owner, 2026-12-04: "Cool. Build it!"; COMPOSITOR.md "The present"): the finished canvas, composed front to back in working values, turned into the panel's codes once a frame.
//!
//! The canvas holds g2t codes (bake.rs, the display's own bake, now the identity): each channel 2^16 · tanh(v) of its working value v (VSF RGB, gamma 2, white 1), premultiplied over black, the fourth lane the canvas's α or a surface's flags.
//! A canvas code c goes to the panel in five steps, all here and nowhere else, in this order since 2026-12-05 (owner: "we have something out of order in the display pipeline. Highlights are smashed."):
//! - the light: v² of v = atanh(c / 2^16), the working value's light (white 1), by one table indexed by the code (`lin`, exact: the code is discrete, nothing is interpolated);
//! - the matrix: the ODT (odt.rs, the panel's primaries) after the room's adaptation (ambient.rs, a diagonal in front of it), one 3 by 3 (`Set::m`), into the panel's three lights;
//! - the roll-off, one a pixel on the norm of its panel lights (owner, 2026-12-05: "a neutral must stay neutral at every level"): t = (p_r^8 + p_g^8 + p_b^8)^(1/8) (within 15 % of the largest channel, C∞ where a max kinks at every crossover), every channel times tanh²(K · √t) / t for absolute and ambient (K so white's norm lands on its share of the peak, tanh²(k) of it; a lone primary has t near its own light and rolls into its top), or for paper times s · t_w / max(t, t_w) (white's brightest channel at the top, a colour past white's norm scaled back to it whole, hue kept); a channel the matrix pushes past the panel's gamut keeps its sign (negative lights code 0);
//! - a grey scales its three channels by one factor, so it keeps white's proportions at every level (the first build of the day rolled each channel on its own and tinted the greys), and above white climbs toward the panel's native white;
//! - the panel's power law: its code, p^(1/γ) of the panel's top (`neon::Odt`'s code tables on NEON, `code16` on the GPU);
//! - the dither (neon.rs `present_pack`, the four phases' blue noise), unchanged.
//! Until 2026-12-05 the roll-off ran per VSF channel before the matrix: the matrix has gain (husky's red row 1.36 R − 0.37 G), so a saturated red rolled to the peak in VSF red came out at 1.36 of the panel's top and the code table clipped it (the smashed highlights in reds, oranges, yellows and magentas; paper's illuminant overshot the same way).
//! The roll-off's curve: on the GPU the literal tanh² (gpu_kernel.rs, `gpu_layout::PRESENT_EXACT`) or the fit below; on NEON the fit, never a table over a continuous value (owner, 2026-12-05): with q = (K · √t / 2)² and r = q / (1 + q), tanh² = r · P(r) and the ratio tanh² / t = (K² / 4) · P(r) / (1 + q), finite at t = 0, P a polynomial of degree `DEG` least-squares fitted (Lawson's weights, so near minimax in relative error) at each set's build for its own k over the panel's whole range (the canvas's top code thru the matrix), C∞, its worst error said on the console.
//! A plain polynomial in √p (degree 8) misses tanh² by 1.5 % at the brightest white over that range (the curve is flat for most of it); r = q / (1 + q) maps it into [0, 1) and needs one reciprocal, no root.
//! Two sets live side by side: the room's (every pixel) and the absolute windows' (ferros_sys `window::ABSOLUTE`: the ODT alone at the person's set stop, on the panel setting the room's white chose), chosen per pixel by the window it shows.
//! A change of the brightness, the white preference or the room's light is a new set, taken by the next composed frame; nothing is baked again anywhere (no rebake, no `EV_BAKE`), the phases are owed the whole screen and presented again.
//!
//! Each set is double-buffered: the one in use, and the one the next change is built in; a reader takes the pair for one row (`now`) and never holds it across a change, which only the render thread makes, between its passes.

use crate::neon;
use crate::odt;
use crate::rollfit;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// The light table's scale: v² · 2^6 in f16, so the canvas's top (v² 34.7) thru a matrix row of gain up to about 2^10 stays inside f16 and the dimmest code's light is a subnormal f16 at most (code 1: 2^-31 of white, under a thousandth of an 8-bit code at any brightness).
pub const LIN_SCALE: f32 = neon::PRESENT_LIN_SCALE;
/// The light table's entries: every 16-bit code, then 2^4 more holding the top's light (the GPU's composed codes can pass 2^16 − 1 by a rounding in the front's sum, gpu_kernel.rs).
pub const LIN_LEN: usize = (1 << 16) + (1 << 4);
/// The roll-off polynomial's degree: 6 holds the worst error under 2^-13 of the peak at every brightness (2026-12-05, the host's fit: 8.3e-5 relative over the brightest set's whole range).
pub const DEG: usize = neon::ROLL_TERMS - 1;
const _: () = assert!(rollfit::TERMS == neon::ROLL_TERMS);

/// One white's and one matrix's present.
pub struct Set {
    /// The matrix (`m`) and the panel's code as NEON's tables (`neon::Odt`: c0 and c1 the matrix as E's gains and K, the nudge and scale tables the code).
    pub odt: neon::Odt,
    /// The roll-off's constants (`neon::Roll`).
    pub roll: neon::Roll,
    /// The roll-off's gain (for `Light::Clip`, the gain whose white share is its scale: the degauss's reference).
    pub k: f32,
    /// How the light rolls off (`Light`).
    pub how: Light,
    /// Panel rows by VSF columns: the ODT after the adaptation.
    pub m: [[f32; 3]; 3],
    /// Each panel channel's light for the working white at the E peak, a share of the channel's top: the matrix's row sums.
    pub w: [f32; 3],
    /// The fit's worst error over the set's range, of the peak, and relative (0 for a clip).
    pub worst: (f32, f32),
}

/// A set's roll-off: how a panel channel's light p (white 1 on every channel, `Set::m`) goes to the panel, as a share of that channel's white at the E peak.
#[derive(Clone, Copy, PartialEq)]
pub enum Light {
    /// The roll-off (absolute and ambient): white at tanh²(k) of the E peak, each panel channel rolling into its own top (`build`).
    Tanh(f32),
    /// Set by nothing since 2026-12-08, when paper took the roll-off (the owner: "paper should def max out where absolute does and have the high end rolloff so we don't crush highlights."); kept while the NEON and GPU kernels still carry its select.
    #[allow(dead_code)]
    /// No headroom for white (paper; owner, 2026-12-04: "Should be no highlight headroom either"): white at s of the E peak (one over the white's brightest panel channel where the panel reaches the room's white, so that channel is at full code; less below the panel's dimmest), each panel channel linear to its own top and held there (owner, 2026-12-05).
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
/// Each canvas code's light (f16 bits, v² · `LIN_SCALE`), made once: the code's meaning never changes.
static mut LIN: usize = 0;
/// The panel's code by a light's f16 bits (the GPU's, `code16`), made once: the gamma does not change.
static mut CODE16: usize = 0;
static ROOM: AtomicUsize = AtomicUsize::new(0);
static ABS: AtomicUsize = AtomicUsize::new(2);
/// Whether the absolute windows have a set of their own (the white preference not absolute); else they take the room's, which is then theirs.
static ABS_ON: AtomicBool = AtomicBool::new(false);
/// Counts every change: the GPU copies the words again when it moved (gpu.rs `present_update`).
static GEN: AtomicU32 = AtomicU32::new(0);

/// The baked code at the panel's top (bake.rs `TOP`): Q16 of the 8-bit link's top code, `b >> 8` the code.
const TOP: f32 = 65472.;

/// The fixed tables made: before the first `set`, at the render thread's start.
pub fn init() {
    unsafe {
        let l = alloc::vec![0u16; LIN_LEN].leak();
        for (c, e) in l.iter_mut().enumerate() {
            // WHY the min: the entries past the field's top hold the top's light (`LIN_LEN`): a GPU code past 2^16 − 1 is the top by a rounding, never a light past it.
            let v = libm::atanh((c.min(65535)) as f64 * (1. / 65536.));
            *e = odt::f32_to_f16((v * v) as f32 * LIN_SCALE);
        }
        LIN = l.as_ptr() as usize;
        let gm = 1. / odt::panel_gamma();
        let t = alloc::vec![0u16; 1 << 16].leak();
        for (h, e) in t.iter_mut().enumerate() {
            let ex = h >> 10 & 31;
            // As NEON's code tables (`neon::Odt`): a negative light (the sign bit, a channel out of the panel's gamut) and a subnormal one (exponent 0, under 2^-28 of the peak) code 0; infinity (exponent 31, no mantissa) the top.
            // A NaN (exponent 31 with a mantissa) codes 0, not the top (2026-12-07, the Pro on Ter: still white speckles wherever the wallpaper showed under 1 % thru a black edge, gone in paper).
            // The roll-off's norm is three square roots of a sum of eighth powers, and a near-black pixel's sum is an f32 subnormal: the GPU's reciprocal root is taken to answer infinity there, the next root infinity times 0, so the ratio is a NaN on a pixel whose true light is within a code of black.
            // That cause is read from the symptom and a host model, not measured on the GPU (the emulator computes subnormals exactly); the measurement is a gputest job on a development device.
            *e = if h & 0x8000 != 0 || ex == 0 || (ex == 31 && h & 0x3FF != 0) {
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

/// The light of the canvas's top code, v² (34.7): the most any channel of the canvas carries.
fn top_light() -> f64 {
    let v = libm::atanh(65535. / 65536.);
    v * v
}

/// The eighth-power norm of three lights (`neon::Roll`).
fn norm8(p: [f32; 3]) -> f32 {
    libm::powf(p.iter().map(|&x| libm::powf(libm::fabsf(x), 8.)).sum::<f32>(), 1. / (1 << 3) as f32)
}

/// Slot `s` built for light `how` and matrix `m` (the ODT after the adaptation): the roll-off's constants on the pixel's norm and, for a roll-off, its polynomial fitted over this set's range.
unsafe fn build(s: usize, how: Light, m: [[f32; 3]; 3]) {
    unsafe {
        let slot = &mut (*(&raw mut SETS))[s];
        // White's light on each panel channel, a share of the channel's top at the E peak: the rows' sums; and its norm.
        let w: [f32; 3] = core::array::from_fn(|r| m[r][0] + m[r][1] + m[r][2]);
        let tw = norm8(w);
        // The panel's whole range on this matrix: the canvas's top on every channel a row weighs, positive or negative, its largest row's, and the norm at most 3^(1/8) of the largest channel.
        let span = libm::pow(3., 1. / 8.) * (0..3).map(|r| (0..3).map(|c| libm::fabsf(m[r][c])).sum::<f32>()).fold(0., f32::max) as f64 * top_light();
        let peak = odt::F16_SCALE as f32;
        let (k, roll, worst) = match how {
            Light::Tanh(k) => {
                // One roll-off on the norm (owner, 2026-12-05: a neutral stays neutral at every level): tanh²(K √t) with white's norm landing on its share of the peak, tanh²(K √t_w) = tanh²(k) · t_w, and every channel times tanh²(K √t) / t (`neon::Roll`). odt.rs `roll_off` holds a share at 0.999 of the top.
                let t = libm::tanhf(k);
                let kz = odt::roll_off(t * t * tw, 1.) / libm::sqrtf(tw);
                let cq = kz * kz / 4.;
                let (c, worst, rel) = rollfit::fit(cq as f64 * span);
                let roll = neon::Roll { cq, scale: peak * cq / LIN_SCALE, tw, kz, c, clip: false };
                (k, roll, (worst, rel))
            }
            // Paper: the light linear, white's brightest channel at the top (s), a colour past white's norm scaled back to it whole.
            Light::Clip(sc) => (odt::roll_off(sc, 1.), neon::Roll { cq: 0., scale: peak * sc * tw / LIN_SCALE, tw, kz: 0., c: [0.; DEG + 1], clip: true }, (0., 0.)),
        };
        // The code's tables and the matrix in NEON's gains-and-K form: k is unused there now (the light is the table's, the roll-off `roll`'s).
        *slot = Some(Set { odt: odt::odt_tables_kmg(k, m, 1. / odt::panel_gamma()), roll, k, how, m, w, worst });
    }
}

/// A new present: the room's set for light `k` and matrix `m` (the ODT after the adaptation), and the absolute windows' own (`abs`: their gain and the ODT alone) or None while they take the room's. The render thread's, at start (before anything is presented) and at each change of the brightness, the white preference or the room's light; taken by the next composed frame.
/// Answers the room's fit and the absolute windows' (their worst error of the peak and relative; None for a clip or no set of their own), for the console.
pub fn set(k: Light, m: [[f32; 3]; 3], abs: Option<(f32, [[f32; 3]; 3])>) -> (Option<(f32, f32)>, Option<(f32, f32)>) {
    unsafe {
        let first = (*(&raw const SETS))[0].is_none();
        let s = if first { 0 } else { ROOM.load(Ordering::Acquire) ^ 1 };
        build(s, k, m);
        let room = (*(&raw const SETS))[s].as_ref().unwrap_unchecked();
        let room_fit = (!room.roll.clip).then_some(room.worst);
        let mut abs_fit = None;
        match abs {
            Some((ka, ma)) => {
                let a = if (*(&raw const SETS))[2].is_none() { 2 } else { ABS.load(Ordering::Acquire) ^ 1 };
                build(a, Light::Tanh(ka), ma);
                abs_fit = Some((*(&raw const SETS))[a].as_ref().unwrap_unchecked().worst);
                ABS.store(a, Ordering::Release);
                ABS_ON.store(true, Ordering::Release);
            }
            None => ABS_ON.store(false, Ordering::Release),
        }
        ROOM.store(s, Ordering::Release);
        GEN.fetch_add(1, Ordering::AcqRel);
        (room_fit, abs_fit)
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

/// Each canvas code's light (`LIN_LEN` f16 bits, v² · `LIN_SCALE`): the GPU's copy of it.
pub fn lin() -> &'static [u16] {
    // SAFETY: `init` made `LIN_LEN` entries here for the process.
    unsafe { core::slice::from_raw_parts(LIN as *const u16, LIN_LEN) }
}

/// The panel's code by a light's f16 bits (2^16 u16, the E peak's light at 2^14): the GPU's power law, one load a channel.
pub fn code16() -> &'static [u16] {
    // SAFETY: `init` made 2^16 entries here for the process.
    unsafe { core::slice::from_raw_parts(CODE16 as *const u16, 1 << 16) }
}

/// 16 canvas pixels at `src` into the panel's codes at `dst` (which may be `src`), each pixel's fourth lane kept: each channel's light by the code's table, then the room's matrix, roll-off and code (the absolute windows' where bit j of `abs` is set for pixel j; neon.rs `present16_lights`). Sixteen black pixels are black codes without the tables (the deck's black, most of a dark screen).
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
        let lt = LIN as *const u16;
        // A canvas code is a u16: every index is inside the table's `LIN_LEN` entries.
        for i in 0..48 {
            l[i] = *lt.add(q[i] as usize);
        }
        let lv = |i: usize| vld1q_u16(l.as_ptr().add(8 * i));
        let ls = [lv(0), lv(1), lv(2), lv(3), lv(4), lv(5)];
        neon::present16_lights(&p.room.odt, &p.room.roll, ls, v0.3, v1.3, dst);
        if abs != 0 {
            let mut a = [0u64; 16];
            neon::present16_lights(&p.abs.odt, &p.abs.roll, ls, v0.3, v1.3, a.as_mut_ptr());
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
