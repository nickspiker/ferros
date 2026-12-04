//! The bake (COMPOSITOR.md "Baked"; owner, 2026-11-12: "if the GPU touches it last and we precompute the tanh highlight colours for all elements then it's a straight thru render and a sqrt to get the gamma close (we'd bake the diff in the precomputed colours but that makes the last step a sqrt instead)").
//!
//! Every pixel the display composes is in the panel's own codes: VSF RGB working values (gamma 2, white at Q14) thru the roll-off (tanh in root space, white at its share of the peak), the ODT to the panel's primaries (E's gains in its row sums) and the panel's 1/2.19, as a fraction of the panel's top code in Q16 (65535 is code 255.996 of the 8-bit link, `b >> 8` the code, its low byte the fraction the dither spends). The owner's last step, the root, is in the bake too: the canvas has always held roots (gamma 2 working values, fluor's g2t codes), so compositing stays where it was, in root space after the roll-off, and the present is only the dither and the pack (neon.rs `present_pack`).
//!
//! What it costs: once per colour (`px`, `rgb8`: the theme's palette, the inks, the glows, at each draw op), once per image (`working_row`, `g2t_row`, `codes_row`: the icons as they are built, the wallpaper as it loads, the console's rows as they decode), per frame only for a window whose surface is not baked (format 0 or 1). A brightness change bakes everything again (the render thread's `rebake`, the windows' `EV_BAKE`); the owner, 2026-11-12: "I don't particularly plan on putting quick brightness changing in the UI".
//!
//! The parameters live in two slots, the one in use and the one the next change is built in, with a generation: a reader takes the slot in use for one draw or one row and never holds it across a change (`now`).
//! Since 2026-12-04 a second pair holds the absolute windows' bake (`abs`): with the white preference other than absolute the room's bake carries the room's adaptation and white (ambient.rs), and a window that declares its colour absolute (ferros_sys `window::ABSOLUTE`, the camera's preview, a picture, a video) keeps E at the set stop thru the ODT alone.

use crate::{neon, odt};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// One brightness's bake.
pub struct Bake {
    /// The ODT's NEON tables (neon.rs `Odt`) for this white: the images' and the legacy surfaces' path.
    pub odt: neon::Odt,
    /// The roll-off's gain on a working value (white 1): atanh(√(white / peak)).
    pub k: f32,
    /// The ODT, panel rows by VSF columns (odt.rs `odt`), after the room's adaptation (ambient.rs) for the room's bake: what op 65 hands an app.
    pub m: [[f32; 3]; 3],
    /// One over the panel's gamma.
    pub g: f32,
    /// Each 8-bit gamma 2 code's light (c / 255 the working value): the palette's (`rgb8`).
    l8: *const f32,
    /// √p (0 to 1 in `CODE_STEPS` steps, one past for the interpolation) to the baked code, √p^(2/γ) × 65472: the panel's code by the root of its light, which keeps the dark end's steps fine.
    code: *const f32,
    /// A 16-bit g2t code's light (f16 bits, the E peak at 2^14): tanh²(k · atanh(c / 2^16)) × 2^14, every code; fluor's pixels and the wallpaper's codes (`g2t_row`, `codes_row`).
    light: *mut u16,
    /// White (1, 1, 1) baked, Q16 a channel: the blend modes' unit (main.rs `fold`).
    pub white: [u32; 3],
    /// A baked code's panel light (`unbake_px`): (4i / TOP)^γ at step i, a step every 4 codes, `UNP_STEPS` + 1 of them.
    to_p: *const f32,
    /// The working value (Q14, as f32) of each root of a VSF light (`unbake_px`): atanh(√l) / k at √l = i / `UNV_STEPS`, `UNV_STEPS` + 1 of them, the last held at the working field's top.
    to_v: *const f32,
    /// The ODT inverted: panel light back to VSF light.
    inv: [[f32; 3]; 3],
}

/// The code table's steps.
const CODE_STEPS: usize = 1 << 12;
/// The unbake's light table's steps (`Bake::to_p`): one every 4 codes. Linear between them, x^γ is off by about 10^-9 of the peak's light at most (a step squared over 8, times the curve's second derivative, at most 2.6), which after the root is under a fifth of a working step even next to black.
const UNP_STEPS: usize = 1 << 14;
/// The unbake's root table's steps (`Bake::to_v`), as main.rs `UNBAKE_V`.
const UNV_STEPS: usize = 1 << 12;
/// Each slot's f32 tables, one allocation: the palette's lights, the codes, the unbake's lights and roots.
const TABLE_LEN: usize = 256 + CODE_STEPS + 2 + UNP_STEPS + 1 + UNV_STEPS + 1;
/// The baked code at the panel's peak: the old present's Q4 top (16368, 1023 × 16) times four, so a code means what it did.
pub const TOP: f32 = 65472.;

/// The bakes' slots: 0 and 1 the room's (every pixel the display bakes for itself, and every window not absolute), 2 and 3 the absolute windows' (`abs`, ambient.rs), each pair the one in use and the one the next change is built in.
static mut SLOTS: [Option<Bake>; 4] = [None, None, None, None];
/// The room's slot in use.
static NOW: AtomicUsize = AtomicUsize::new(0);
/// The absolute windows' slot in use (2 or 3), while they have a bake of their own (`ABS_ON`).
static ABS_NOW: AtomicUsize = AtomicUsize::new(2);
/// Whether the absolute windows have a bake of their own (the white preference not absolute: SETTINGS.md "The display's white"); else they take the room's, which is then E at the set stop.
static ABS_ON: AtomicBool = AtomicBool::new(false);
/// Counts every bake set, the room's and the absolute windows' alike (they change in the same pass): a cache made under another generation is stale.
static GEN: AtomicU32 = AtomicU32::new(0);
/// The four slots' light tables (`Bake::light`), allocated once at start (4 × 128 KiB, before the heap's mark), and their palette and code tables (`Bake::l8`, `Bake::code`: 17 KiB each, with the unbake's). On the heap, not in the `Bake`: the display's first thread has a 64 KiB stack, and a `Bake` built there with its tables in it ran past it (2026-11-12, the first start on the 8a: a permission fault at sp).
static mut LIGHTS: [usize; 4] = [0; 4];
static mut TABLES: [usize; 4] = [0; 4];

/// The bake in use. Its slot is rebuilt only by the second `set` after this one, so a reader holds it for a draw or a row, never across frames.
#[inline]
pub fn now() -> &'static Bake {
    // SAFETY: `set` fills a slot before it is published by `NOW`, and the first `set` runs at start before any reader (the render thread's start, before the workers and the console).
    unsafe { (*(&raw const SLOTS))[NOW.load(Ordering::Acquire)].as_ref().unwrap_unchecked() }
}

/// The bake an absolute window is made with (ferros_sys `window::ABSOLUTE`; owner, 2026-12-04: "think about camera and how we may want to honor absolute profiles and not honor the screen rendering preferences but only for that window section"): E at the person's set stop thru the ODT alone, on the panel setting the room's bake chose. The room's own while the white preference is absolute.
#[inline]
pub fn abs() -> &'static Bake {
    if !ABS_ON.load(Ordering::Acquire) {
        return now();
    }
    // SAFETY: `set_abs` fills its slot before `ABS_NOW` and `ABS_ON` publish it; a slot is rebuilt only by the second `set_abs` after.
    unsafe { (*(&raw const SLOTS))[ABS_NOW.load(Ordering::Acquire)].as_ref().unwrap_unchecked() }
}

/// The bake before the one in use (its slot is the other, and stays as it was until the next `set`): what a re-bake undoes (main.rs `wall_rebake_rows`). At start, the one in use.
#[inline]
pub fn before() -> &'static Bake {
    // SAFETY: as `now`; a slot never filled (the first `set` only) falls back to the one in use.
    unsafe {
        let slots = &*(&raw const SLOTS);
        let i = NOW.load(Ordering::Acquire);
        slots[i ^ 1].as_ref().unwrap_or_else(|| slots[i].as_ref().unwrap_unchecked())
    }
}

/// The bake's generation: every `set` moves it.
#[inline]
pub fn generation() -> u32 {
    GEN.load(Ordering::Acquire)
}

/// The identity: no adaptation (the absolute white, and every bake until 2026-12-04).
pub const IDENTITY: [[f32; 3]; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

/// A new room bake for `white` and the E peak it rolls off into (main.rs `brightness`), its working colours first thru `adapt` (VSF RGB to VSF RGB, the room's von Kries, ambient.rs; `IDENTITY` for none), built into the slot not in use and then made current. The render thread's, at start (before anything is drawn) and at a change of the brightness or the room.
pub fn set(white: f32, peak_e: f32, adapt: &[[f32; 3]; 3]) {
    unsafe {
        if LIGHTS[0] == 0 {
            for k in 0..4 {
                LIGHTS[k] = alloc::vec![0u16; 1 << 16].leak().as_mut_ptr() as usize;
                TABLES[k] = alloc::vec![0f32; TABLE_LEN].leak().as_mut_ptr() as usize;
            }
        }
        let first = (*(&raw const SLOTS))[0].is_none();
        let s = if first { 0 } else { NOW.load(Ordering::Acquire) ^ 1 };
        build(s, white, peak_e, adapt);
        NOW.store(s, Ordering::Release);
        GEN.fetch_add(1, Ordering::AcqRel);
    }
}

/// The absolute windows' own bake (`abs`) for `white` and the E peak the room's bake chose, no adaptation: before the room's `set` of the same pass, whose generation covers both.
pub fn set_abs(white: f32, peak_e: f32) {
    unsafe {
        let s = if (*(&raw const SLOTS))[2].is_none() { 2 } else { ABS_NOW.load(Ordering::Acquire) ^ 1 };
        build(s, white, peak_e, &IDENTITY);
        ABS_NOW.store(s, Ordering::Release);
        ABS_ON.store(true, Ordering::Release);
    }
}

/// The absolute windows back on the room's bake (the white preference absolute again).
pub fn abs_follow() {
    ABS_ON.store(false, Ordering::Release);
}

/// Slot `s` built for `white`, `peak_e` and `adapt` (the tables `set` allocated).
unsafe fn build(s: usize, white: f32, peak_e: f32, adapt: &[[f32; 3]; 3]) {
    unsafe {
        let k = libm::atanh(libm::sqrt((white / peak_e).min(0.999) as f64)) as f32;
        let o = odt::odt();
        // The ODT after the adaptation: panel rows by VSF columns, o · adapt.
        let m: [[f32; 3]; 3] = core::array::from_fn(|r| core::array::from_fn(|c| o[r][0] * adapt[0][c] + o[r][1] * adapt[1][c] + o[r][2] * adapt[2][c]));
        let g = 1. / odt::panel_gamma();
        let (l8, rest) = core::slice::from_raw_parts_mut(TABLES[s] as *mut f32, TABLE_LEN).split_at_mut(256);
        let (code, rest) = rest.split_at_mut(CODE_STEPS + 2);
        let (to_p, to_v) = rest.split_at_mut(UNP_STEPS + 1);
        for (i, e) in to_p.iter_mut().enumerate() {
            *e = odt::pow((i << 2) as f32 * (1. / TOP), 1. / g);
        }
        for (i, e) in to_v.iter_mut().enumerate() {
            // WHY the min: atanh runs to infinity at the peak (the last step); the working field's top is 65535 (4.0 less a step), where `unbake_tables`' cast holds it too. An infinite step would make the interpolation's (b − a) · 0 a NaN.
            *e = (libm::atanhf(i as f32 * (1. / UNV_STEPS as f32)) / k * 16384.).min(65535.);
        }
        for (c, l) in l8.iter_mut().enumerate() {
            let t = libm::tanhf(k * c as f32 * (1. / 255.));
            *l = t * t;
        }
        for (i, e) in code.iter_mut().enumerate() {
            *e = odt::pow(i as f32 * (1. / CODE_STEPS as f32), 2. * g) * TOP;
        }
        let light = core::slice::from_raw_parts_mut(LIGHTS[s] as *mut u16, 1 << 16);
        for (c, e) in light.iter_mut().enumerate() {
            let t = libm::tanh(k as f64 * libm::atanh(c as f64 * (1. / 65536.)));
            *e = odt::f32_to_f16((t * t * odt::F16_SCALE) as f32);
        }
        // Made in its slot, not on the stack and moved there.
        let slot = &mut (*(&raw mut SLOTS))[s];
        *slot = Some(Bake { odt: odt::odt_tables_m(white, peak_e, m), k, m, g, l8: l8.as_ptr(), code: code.as_ptr(), light: light.as_mut_ptr(), white: [0; 3], to_p: to_p.as_ptr(), to_v: to_v.as_ptr(), inv: invert(&m) });
        let b = slot.as_mut().unwrap_unchecked();
        let w = b.px([1., 1., 1.]);
        b.white = [w as u32 & 0xFFFF, (w >> 16) as u32 & 0xFFFF, (w >> 32) as u32 & 0xFFFF];
    }
}

impl Bake {
    /// A panel light (the E peak at 1) to its baked code: thru the root, the table, linear between its steps. A light under 0 (a channel out of the panel's gamut) has no root: NaN all the way, which the cast makes code 0, as the NEON path's tables do. The cast saturates too (an f32 to an integer stops at the type's ends).
    #[inline]
    fn code(&self, p: f32) -> u64 {
        let r = libm::sqrtf(p) * CODE_STEPS as f32;
        // WHY the test: a light past the peak (a saturated colour beyond the panel's primaries, VSF red's panel red at 1.36) runs past the table's last step; its code is worked out whole, and the cast holds it at the top as the NEON path's saturating shift does.
        if r >= CODE_STEPS as f32 {
            return (odt::pow(p, self.g) * TOP) as u16 as u64;
        }
        let i = r as usize;
        let f = r - i as f32;
        // SAFETY: `set` allocated `CODE_STEPS + 2` entries here for the process; `i + 1` is at most `CODE_STEPS` (r is under `CODE_STEPS` past the test, and NaN casts to 0).
        let code = unsafe { core::slice::from_raw_parts(self.code, CODE_STEPS + 2) };
        (code[i] + (code[i + 1] - code[i]) * f) as u16 as u64
    }

    /// Panel lights (E's peak at 1) to a baked pixel's channels.
    #[inline]
    fn of_lights(&self, l: [f32; 3]) -> u64 {
        let m = &self.m;
        let p = |r: usize| m[r][0] * l[0] + m[r][1] * l[1] + m[r][2] * l[2];
        self.code(p(0)) | self.code(p(1)) << 16 | self.code(p(2)) << 32
    }

    /// A working colour (VSF RGB, gamma 2, white at 1.0, so a Q14 value over 16384) baked: its channels, α 0 (the caller's).
    pub fn px(&self, v: [f32; 3]) -> u64 {
        let l = v.map(|v| {
            let t = libm::tanhf(self.k * v);
            t * t
        });
        self.of_lights(l)
    }

    /// This bake's NEON tables with the roll-off's gain on a working value times `s` (the screenshot's degauss, degauss.rs): only `light16`'s and `light16h`'s k lanes change, so `neon::bake16` with them gives each pixel the light of its working value times s², rolled off as every light is (tanh in root space: light past white lands in the panel's headroom, the peak only approached).
    pub fn gained(&self, s: f32) -> neon::Odt {
        use core::arch::aarch64::*;
        let mut o = self.odt;
        // The same lanes `odt::odt_tables` fills: k/2^14 (f32, `light16`) and k/2^11 (f16, `light16h`).
        unsafe {
            o.k = vsetq_lane_f32::<0>(self.k * s * (1. / (1 << 14) as f32), o.k);
            o.hk = vsetq_lane_u16::<0>(odt::f32_to_f16(self.k * s * (1. / (1 << 11) as f32)), o.hk);
        }
        o
    }

    /// The tables a GPU job bakes with (the display's GPU compose, gpu.rs, GPU-COMPOSE.md step 4): each 16-bit g2t code's light (f16 bits, the E peak at 2^14) and √p's code (`CODE_STEPS` + 2 f32), as this bake holds them.
    pub fn tables(&self) -> (&[u16], &[f32]) {
        // SAFETY: `set` filled 2^16 and `CODE_STEPS + 2` entries here for the process.
        unsafe { (core::slice::from_raw_parts(self.light, 1 << 16), core::slice::from_raw_parts(self.code, CODE_STEPS + 2)) }
    }

    /// A baked pixel's channels (R, G, B in bits 0-15, 16-31, 32-47) back to the working values they were baked from, Q14 (white 16384) as f32, unrounded: each code's panel light (`to_p`, linear between its steps), the ODT inverted back to VSF light, its root unrolled (`to_v`, linear between its steps). `unbake_with`'s math with this bake's own tables, for one pixel at a time (main.rs `partial_under`: a window's pixel behind a partly covered one). A premultiplied pixel (codes of its light over black) gives its light over black, the premultiplied working value. Approximate only where the bake lost something for good, as `unbake_with`: past the panel's gamut and in the roll-off's last stops.
    #[inline]
    pub fn unbake_px(&self, c: u64) -> [f32; 3] {
        // SAFETY: `set` filled `UNP_STEPS + 1` and `UNV_STEPS + 1` entries here for the process.
        let (to_p, to_v) = unsafe { (core::slice::from_raw_parts(self.to_p, UNP_STEPS + 1), core::slice::from_raw_parts(self.to_v, UNV_STEPS + 1)) };
        // A 16-bit code's step is at most 65535 >> 2 = UNP_STEPS − 1, so `i + 1` is in the table.
        let p = |sh: u32| {
            let c = (c >> sh & 0xFFFF) as usize;
            let i = c >> 2;
            to_p[i] + (to_p[i + 1] - to_p[i]) * ((c & 3) as f32 * 0.25)
        };
        let q = [p(0), p(16), p(32)];
        let inv = &self.inv;
        core::array::from_fn(|r| {
            let l = inv[r][0] * q[0] + inv[r][1] * q[1] + inv[r][2] * q[2];
            // WHY the max: a colour the bake held at a channel's 0 (out of the panel's gamut) inverts to a light a little under 0, which has no root; its NaN would carry thru the compose and wipe the front layer's light on that channel too. 0 is what `unbake_with` makes of it (its cast of the NaN).
            let x = libm::sqrtf(l.max(0.)) * UNV_STEPS as f32;
            // WHY the min: the inverse of codes the bake rounded or held at the top can land past the peak's light, its root past the table's last step (an index past the table); the step's share past 1 then runs on to the field's top, as `unbake_with`.
            let i = (x as usize).min(UNV_STEPS - 1);
            to_v[i] + (to_v[i + 1] - to_v[i]) * (x - i as f32)
        })
    }

    /// A G#RRGGBB colour (8-bit VSF RGB gamma 2 codes, white at 255: the theme's, the ops') baked: its channels, α 0.
    #[inline]
    pub fn rgb8(&self, c: u32) -> u64 {
        // SAFETY: `set` allocated 256 entries here for the process; an 8-bit index.
        let l8 = unsafe { core::slice::from_raw_parts(self.l8, 256) };
        self.of_lights([l8[(c >> 16 & 0xFF) as usize], l8[(c >> 8 & 0xFF) as usize], l8[(c & 0xFF) as usize]])
    }

    /// A row of working pixels baked in place, 16 at a time (`neon::bake16`), each pixel's fourth lane kept; a tail under 16 thru a padded block.
    pub fn working_row(&self, row: &mut [u64]) {
        let n = row.len();
        let mut x = 0;
        unsafe {
            while x + 16 <= n {
                neon::bake16(&self.odt, row.as_ptr().add(x), row.as_mut_ptr().add(x));
                x += 16;
            }
        }
        if x < n {
            let mut pad = [0u64; 16];
            pad[..n - x].copy_from_slice(&row[x..]);
            unsafe { neon::bake16(&self.odt, pad.as_ptr(), pad.as_mut_ptr()) };
            row[x..].copy_from_slice(&pad[..n - x]);
        }
    }

    /// A row of fluor's 16-bit pixels (`G2T16`: α in bits 48-63, each channel's premultiplied darkness of a g2t code, R in bits 32-47) baked into `dst`, as main.rs `working` decoded them: each channel's light over black is the code α − darkness, its light by the table; the fourth lane its transparency (bits 49-62, Q14), which is exactly the see-through bit (2^14 << 49 = 2^63) where α is 0. WHY the saturating subtract: the pixels may be another process's (a window's surface), and darkness ≤ α is fluor's invariant there, not one the display can prove; a pixel breaking it would index past the table. fluor's own pixels decode exactly.
    pub fn g2t_row(&self, src: &[u64], dst: &mut [u64]) {
        // WHY the min: the two rows are the caller's; only the pixels both hold are baked.
        let n = src.len().min(dst.len());
        unsafe { self.g2t_ptr(src.as_ptr(), dst.as_mut_ptr(), n) };
    }

    /// `g2t_row` over one buffer, in place.
    pub fn g2t_in_place(&self, buf: &mut [u64]) {
        unsafe { self.g2t_ptr(buf.as_ptr(), buf.as_mut_ptr(), buf.len()) };
    }

    /// `g2t_row`'s work on `n` pixels from `src` into `dst`, which may be the same: each block of 16 is read whole before it is written.
    unsafe fn g2t_ptr(&self, src: *const u64, dst: *mut u64, n: usize) {
        let light = unsafe { core::slice::from_raw_parts(self.light, 1 << 16) };
        let mut x = 0;
        while x < n {
            let m = (n - x).min(16);
            let (mut l, mut a) = ([0u16; 48], [0u16; 16]);
            for j in 0..m {
                let p = unsafe { *src.add(x + j) };
                let al = p >> 48;
                let ch = |sh: u32| light[al.saturating_sub(p >> sh & 0xFFFF) as usize];
                l[j] = ch(32);
                l[16 + j] = ch(16);
                l[32 + j] = ch(0);
                a[j] = ((16384 - (al >> 2)) << 1) as u16;
            }
            let mut out = [0u64; 16];
            unsafe {
                use core::arch::aarch64::*;
                let v = |i: usize| vld1q_u16(l.as_ptr().add(8 * i));
                neon::bake16_lights(&self.odt, [v(0), v(1), v(2), v(3), v(4), v(5)], vld1q_u16(a.as_ptr()), vld1q_u16(a.as_ptr().add(8)), out.as_mut_ptr());
                core::ptr::copy_nonoverlapping(out.as_ptr(), dst.add(x), m);
            }
            x += m;
        }
    }

    /// A row of opaque pixels whose lanes hold 16-bit g2t codes (the wallpaper as the loader puts it, red in bits 0-15) baked in place, α whole.
    pub fn codes_in_place(&self, row: &mut [u64]) {
        let light = unsafe { core::slice::from_raw_parts(self.light, 1 << 16) };
        let n = row.len();
        let mut x = 0;
        while x < n {
            let m = (n - x).min(16);
            let mut l = [0u16; 48];
            for j in 0..m {
                let p = row[x + j];
                l[j] = light[(p & 0xFFFF) as usize];
                l[16 + j] = light[(p >> 16 & 0xFFFF) as usize];
                l[32 + j] = light[(p >> 32 & 0xFFFF) as usize];
            }
            let mut out = [0u64; 16];
            unsafe {
                use core::arch::aarch64::*;
                let v = |i: usize| vld1q_u16(l.as_ptr().add(8 * i));
                let a = vdupq_n_u16(0xFFFF);
                neon::bake16_lights(&self.odt, [v(0), v(1), v(2), v(3), v(4), v(5)], a, a, out.as_mut_ptr());
            }
            row[x..x + m].copy_from_slice(&out[..m]);
            x += m;
        }
    }

    /// The tables this bake is undone with (`unbake_with`): each code's panel light (`to_p`, every code), and the working value of each root of a VSF light (`to_v`, its length less one steps over √l: atanh(√l) / k). About 65536 powers: a few ms.
    pub fn unbake_tables(&self, to_p: &mut [f32], to_v: &mut [u16]) {
        for (c, e) in to_p.iter_mut().enumerate() {
            *e = odt::pow(c as f32 * (1. / TOP), 1. / self.g);
        }
        let n = to_v.len() - 1;
        for (i, e) in to_v.iter_mut().enumerate() {
            // atanh runs to infinity at the peak: the roots past every working value (4.0) cast to the field's top.
            *e = (libm::atanhf(i as f32 / n as f32) / self.k * 16384.) as u16;
        }
    }

    /// The bake undone (a screen capture, op 30, tools/screencap: VSF RGB working values, as before the bake; the wallpaper at a brightness change, baked again after until its source is read again, main.rs `wall_refresh`): each pixel's codes to panel light (`to_p`), the ODT inverted back to VSF light, its root unrolled (`to_v`, linear between its steps, rounded), as working values with their fourth lane kept. Opaque composites, so their premultiplied codes are their colours. Approximate where the bake lost something for good: past the panel's gamut (a channel held at 0 or the top) and in the roll-off's last stops.
    /// Until 2026-11-12 the root table was read at the step below: its 4096 steps run to the peak, so a dim bake (white at a quarter of the root, brightness 128) left about a thousand of them under white, and every step down was a bias toward black. One brightness change and back on the 8a moved 97 % of a smooth stretch of the wallpaper, 46 g2t codes darker on average, and halved its distinct values (1141 to 641): the banding the owner saw.
    pub fn unbake_with(&self, buf: &mut [u64], to_p: &[f32], to_v: &[u16]) {
        let n = to_v.len() - 1;
        let inv = invert(&self.m);
        for p in buf.iter_mut() {
            let q = [to_p[(*p & 0xFFFF) as usize], to_p[(*p >> 16 & 0xFFFF) as usize], to_p[(*p >> 32 & 0xFFFF) as usize]];
            let w = |r: usize| {
                let l = inv[r][0] * q[0] + inv[r][1] * q[1] + inv[r][2] * q[2];
                // A negative light (a colour the bake held at a channel's 0) has no root: NaN, which the cast makes index 0 and the step NaN, so the value casts to 0, black on that channel.
                let x = libm::sqrtf(l) * n as f32;
                // WHY the min: the inverse of codes the bake rounded or held at the top can land past the peak's light; its root is past the table's last step, which then runs on past the top (the step's share over 1), and the cast holds it at the top.
                let i = (x as usize).min(n - 1);
                let (a, b) = (to_v[i] as f32, to_v[i + 1] as f32);
                (a + (b - a) * (x - i as f32) + 0.5) as u16 as u64
            };
            *p = (*p & 0xFFFF << 48) | w(0) | w(1) << 16 | w(2) << 32;
        }
    }
}

/// A 3 × 3 inverse by cofactors (the ODT is well conditioned: its determinant is about 0.94 on both panels).
fn invert(m: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let c = |r: usize, k: usize| {
        let (r0, r1, k0, k1) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3);
        m[r0][k0] * m[r1][k1] - m[r0][k1] * m[r1][k0]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    core::array::from_fn(|r| core::array::from_fn(|k| c(k, r) / det))
}
