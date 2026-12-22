//! The compose kernel (docs/GPU-COMPOSE.md 1.4, step 2), recorded thru valhall::ssa on the host (build.rs) and shipped as words in the display's image, as compbench's and ferros_clip's are: the device compiles nothing.
//!
//! One invocation a pixel of the owed rect, 16 neighbouring pixels a warp (a 16-pixel block of a row), the blocks row after row. Each pixel, front to back, in g2t codes (bake.rs: 2^16 · tanh of the working value, premultiplied), then presented:
//! 0. The front layer (the glass's edge, the hole's knockout, the bars), made on the CPU (gpu.rs `front_row`, the same arithmetic as main.rs `glass_front` and `bars_front` up to the scene): the channels so far and what of the scene still shows, Q14.
//! 1. The scene: the windows covering the pixel, frontmost first, each read thru its ring as main.rs `src_row` reads it and folded under what is in front of it in g2t codes (main.rs `fold` in Normal: the channels by what still shows, what shows the product with the pixel's own transparency), until nothing shows behind; a see-through pixel of a window that is not opaque adds nothing; a fluor window (G2t16) taken as α less each darkness (bake.rs `g2t_identity`); no window, black.
//! 2. The scene under the front (`under_pm` with the scene opaque: each channel the front's plus the scene's by what still shows), integer, as NEON's.
//! 3. The present (`present`, present.rs's stage on the GPU, 2026-12-04; its order since 2026-12-05): each channel's light by the code's table, the 3 by 3 (the ODT after the room's adaptation, or the ODT alone for a pixel of an absolute window with nothing in front) in f16 pairs, the roll-off on each panel channel in f32 (`roll`), the panel's code by the light's f16 bits, then the dither (BLUE ^ the phase's turn, 0 for a pixel with the no-dither bit), saturating, its high byte, the channels' masks, packed B[31:22] G[21:12] R[11:2] A[1:0].
//!
//! No Porter-Duff over: `under` only, front to back (AGENT.md "Compositing"). Each phase word is written once by one job (feedback_painters_needs_proof).

use crate::gpu_layout::{slot, win};
use valhall::ssa::{self, Compiled, F, H, M, U};

/// Where a set's words are (gpu_layout.rs `set_words`): in uniform slots from this one, or in the block at the address in this uniform slot (the layered kernel's, which has no slots to spare).
#[derive(Clone, Copy)]
pub enum Words {
    Uniform(u8),
    Memory(u8),
}

impl Words {
    /// Word `i` of the set (two a slot, word 0 low).
    fn word(&self, i: u8) -> U {
        match *self {
            Words::Uniform(s) => ssa::uniform(s + i / 2, i % 2),
            Words::Memory(s) => ssa::load(s, U::splat(0), 2, 4 * i as i16),
        }
    }
}

/// Where a kernel's present finds its parts: the uniform slots of the light table and the code table, the room's set's words and the absolute windows' (or none: the layered kernel's windows are the room's), the thresholds and the screen word ([width][turn | the channels' masks << 8]).
pub struct Present {
    pub light: u8,
    pub code: u8,
    pub set: Words,
    pub set_abs: Option<Words>,
    pub blue: u8,
    pub screen: u8,
}

/// One set's matrix and roll-off on a pixel's lights (f16 pairs: (red, green), blue), as present.rs orders them: the panel's three lights (f16 by v2f16 fused multiply-adds, gpu_layout.rs `matrix_words`), widened to f32, the pixel's eighth-power norm t of them over `LIN_SCALE` (three squarings and three roots), one ratio of t (`ratio`) times every channel: the panel's lights at the E peak's scale (2^14).
fn stage(w: &Words, lrg: H, lb: H) -> [F; 3] {
    let (cr, cg) = (H::from_bits(w.word(0)), H::from_bits(w.word(1)));
    let (cb, brg) = (H::from_bits(w.word(2)), H::from_bits(w.word(3)));
    let b22 = H::from_bits(w.word(4));
    // The panel's red and green: column by column, each light broadcast to both lanes.
    let rg = cb.mul_add(lb.lo(), cg.mul_add(lrg.hi(), cr * lrg.lo()));
    // The panel's blue in lane 0: (m20 lr, m21 lg) summed across, plus m22 lb.
    let pb = brg * lrg;
    let b = b22.mul_add(lb, pb + pb.hi());
    let p = [rg.lo_f(), rg.hi_f(), b.lo_f()];
    let e8 = |x: F| {
        let s = x * (1. / LIN_SCALE);
        let a = s * s;
        let b = a * a;
        b * b
    };
    let t = (e8(p[0]) + e8(p[1]) + e8(p[2])).sqrt().sqrt().sqrt();
    let c: [F; 7] = core::array::from_fn(|i| F::from_bits(w.word(9 + i as u8)));
    let f = ratio(t, w.word(5).ne(U::splat(0)), F::from_bits(w.word(6)), F::from_bits(w.word(7)), F::from_bits(w.word(8)), &c);
    p.map(|x| x * f)
}

/// present.rs `LIN_SCALE` (neon.rs `PRESENT_LIN_SCALE`): the light table's v² · 2^6.
const LIN_SCALE: f32 = (1 << 6) as f32;

/// The ratio every channel of a pixel is multiplied by, from its norm t (neon.rs `Roll`): paper's clip, scale / max(t, lim) (WHY the max: the owner's rule, a colour past white's norm t_w = lim scaled back to it whole, hue kept), or the roll-off, scale · tanh²(K √t) / t:
/// - with `PRESENT_EXACT` the literal curve: z = g · √t, tanh z = 1 − 2 / (2^(2 z log2 e) + 1), squared, over t, its limit (`lim`) where t is 0;
/// - else the set's polynomial (NEON's): q = g · t, u = 1 / (1 + q), r = q · u, scale · u · P(r), finite at t = 0 by its form.
/// Both ways are worked out and the set's kind selects (branch free: a set is one or the other for every pixel).
fn ratio(t: F, clip: M, g: F, scale: F, lim: F, c: &[F; 7]) -> F {
    let rolled = if crate::gpu_layout::PRESENT_EXACT {
        let z = t.sqrt() * g;
        let e = (z * (2. * core::f32::consts::LOG2_E)).exp2_hw();
        let th = F::splat(1.) - (e + 1.).rcp() * 2.;
        F::select(t.gt(F::splat(0.)), th * th * scale * t.rcp(), lim)
    } else {
        let q = t * g;
        let u = (q + 1.).rcp();
        let r = q * u;
        let mut acc = c[6];
        for i in (0..6).rev() {
            acc = acc.mul_add(r, c[i]);
        }
        u * acc * scale
    };
    let clipped = scale * t.max(lim).rcp();
    F::select(clip, clipped, rolled)
}

/// A composed pixel's g2t codes `c` (red, green, blue, each at most 2^16 − 1 plus a rounding), its no-dither bit `flag` (0 or 1), whether it shows an absolute window (`abs`), at (x, y): the phase's word.
/// The light: one 16-bit load a channel from the code's table (`present::lin`, its entries past 2^16 − 1 the top's).
/// Then the set's matrix and roll-off (`stage`), the absolute windows' set where the pixel shows one (a block a warp runs only when one of its pixels does).
/// The code: one 16-bit load a channel, the table indexed by the panel light's own f16 bits (present.rs `code16`: negative 0, the peak 65472).
/// Then the dither and the pack as before.
/// `raw`: the pixel shows a window of the panel's own codes (ferros_sys `window::PANEL`, Cal's sweep) with nothing in front: its three codes go to the dither as they are, Q16 of the panel's top, past the light, the set and the code table.
pub fn present(p: &Present, c: [U; 3], flag: U, abs: M, raw: M, x: U, y: U) -> U {
    let low = U::splat(0xFFFF);
    let l: [U; 3] = core::array::from_fn(|i| ssa::load16(p.light, c[i], 1, 0));
    let lrg = H::from_bits(l[0] | (l[1] << 16));
    let lb = H::from_bits(l[2]);
    let o = stage(&p.set, lrg, lb);
    let o = match p.set_abs {
        Some(w) => ssa::when(abs, o, || stage(&w, lrg, lb)),
        None => o,
    };
    let (rgb, bb) = (H::pack(o[0], o[1]).to_bits(), H::pack(o[2], o[2]).to_bits());
    let code = |h: U| ssa::load16(p.code, h, 1, 0);
    let (cr, cg, cb) = (U::select(raw, c[0], code(rgb & low)), U::select(raw, c[1], code(rgb >> 16)), U::select(raw, c[2], code(bb & low)));
    let sc = ssa::uniform(p.screen, 1);
    let th = (ssa::load8(p.blue, ((y & U::splat(15)) << 4) | (x & U::splat(15)), 0, 0) ^ (sc & U::splat(3))) & (flag - U::splat(1));
    let dith = |c: U, m: U| {
        let s = c + th;
        ((s >> 8) - (s >> 16)) & m
    };
    let (mr, mg, mb) = ((sc >> 8) & U::splat(0xFF), (sc >> 16) & U::splat(0xFF), sc >> 24);
    (dith(cb, mb) << 24) | (dith(cg, mg) << 14) | (dith(cr, mr) << 4) | U::splat(3)
}

/// The kernel, compiled.
pub fn record() -> Compiled {
    ssa::begin();
    ssa::reserve(slot::RESERVED);
    ssa::uniform_slots(64);
    let gid = ssa::gid();
    let low = U::splat(0xFFFF);
    // Where this invocation is: block b of the grid, lane i in it; the block's row by a multiply with the reciprocal of the blocks a row (exact: (b + 1/2) / n is at least 1/(2n) from an integer, far above f32's error at these sizes), its column by the remainder.
    let b = gid >> 4;
    let blocks = ssa::uniform(slot::GRID, 0);
    let inv = F::from_bits(ssa::uniform(slot::GRID, 1));
    let row = ((F::from_u32(b) + F::splat(0.5)) * inv).floor().to_u32();
    let col = b - row.wrapping_mul(blocks);
    let (r0, r1) = (ssa::uniform(slot::RECT, 0), ssa::uniform(slot::RECT, 1));
    let (x0, y0, x1) = (r0 & low, r0 >> 16, r1 & low);
    let x = x0 + (col << 4) + (gid & U::splat(15));
    let y = y0 + row;
    let w = ssa::uniform(slot::SCREEN, 0);
    let at = y.wrapping_mul(w) + x;
    ssa::when(x.lt(x1), (), || {
        // 1. The scene: the windows covering the pixel folded front to back (entry 0 is frontmost, gpu.rs `eligible`), and whether the frontmost one covering it is absolute (all ones) or not.
        // Each window's pixel goes under what is in front of it: its channels by what still shows (`t`, Q14), and what shows after it is the product with its own transparency.
        // A pixel nothing shows behind (`t` 0) reads no window further back.
        let zero = U::splat(0);
        let whole = U::splat(16384);
        // The windows are a table in the block (`slot::WINS`, `win::*`, eight words each, frontmost first) walked by a loop, as many as are up (`slot::COUNT`): no count is built into the kernel (owner, 2026-12-22: "Can we not do five hundred layers on the GPU?").
        // The walk ends at the table's end or where nothing shows behind.
        let count = ssa::uniform(slot::COUNT, 0);
        // (red, green, blue, what still shows, [bit 0 the no-dither bit, bit 1 absolute, bit 2 a window covers the pixel, bit 3 the panel's own codes], the next entry): the three bits in one word, a register for the three across the loop.
        let init = (zero, zero, zero, whole, zero, zero);
        let fold = |p: (U, U, U, U, U, U)| {
            let k = p.5;
            let e = |n: i16| ssa::load(slot::WINS, k, 5, 4 * n);
            let (a, c) = (e(win::RECT0), e(win::RECT1));
            let inside: M = x.ge(a & low) & y.ge(a >> 16) & x.lt(c & low) & y.lt(c >> 16);
            let q = ssa::when(inside, (p.0, p.1, p.2, p.3, p.4), || {
                let (ra, rc) = (e(win::RING0), e(win::RING1));
                let (o, flags) = (e(win::ORIGIN), e(win::FLAGS));
                let (rx0, rx1, ry0, ry1) = (ra & low, ra >> 16, rc & low, rc >> 16);
                let ringed = x.ge(rx0) & x.lt(rx1) & y.ge(ry0) & y.lt(ry1);
                // `src_row`: (y − y0 + o) mod H, the sum under 2H.
                let (r, h) = (y - ry0 + o, ry1 - ry0);
                let sy = U::select(ringed, ry0 + U::select(r.ge(h), r - h, r), y);
                // The pixel, by its place from the entry's pixel 0: an app's surface from the surfaces' base, a layer of the display's own (bit 5: the card, the keys) from its block's. Each load runs only for its own kind, so neither reads at the other's place.
                let i = e(win::PIXEL0) + sy.wrapping_mul(w) + x;
                let own = (flags & U::splat(32)).ne(zero);
                let px = ssa::when(!own, (zero, zero), || (ssa::load(slot::SURF, i, 3, 0), ssa::load(slot::SURF, i, 3, 4)));
                let (lo, hi) = ssa::when(own, px, || (ssa::load(slot::OWN, i, 3, 0), ssa::load(slot::OWN, i, 3, 4)));
                // A window of working values (bit 3): each channel's g2t code by the table (bake.rs `working_row`, one 16-bit load a channel), its fourth lane as it is; a warp with no such pixel loads nothing.
                let (lo, hi) = ssa::when((flags & U::splat(8)).ne(zero), (lo, hi), || {
                    let code = |v: U| ssa::load16(slot::WBAKE, v, 1, 0);
                    (code(lo & low) | (code(lo >> 16) << 16), code(hi & low) | (hi & U::splat(0xFFFF_0000)))
                });
                let opaque = (flags & U::splat(1)).ne(zero);
                // A window of codes: see-through by its bit (its channels then nothing, whatever they hold, main.rs `clear_mark`), else its transparency from bits 17 to 30 of the high word (Q14).
                let clear = (hi >> 31).ne(zero);
                let ct = U::select(clear, whole, (hi >> 17) & U::splat(0x3FFF));
                // A fluor window (G2t16: α in bits 48-63, each channel's darkness, red in 32-47): each channel α less its darkness, its light over black (bake.rs `g2t_identity`), its transparency 16384 − α / 4, no flags.
                // WHY the select: the pixels are another process's, and darkness ≤ α is fluor's invariant there, not one the display can prove; a pixel breaking it is black on that channel, never a wrapped code (which would index far past the light table).
                let al = hi >> 16;
                let sub = |d: U| U::select(al.ge(d), al - d, zero);
                let g2t = (flags & U::splat(4)).ne(zero);
                // A layer of canvas pixels (bit 4, draw.rs `Px`: the card's, the keys'): its channels the codes as they are, premultiplied, its α where fluor's is, no flags.
                let canvas = (flags & U::splat(16)).ne(zero);
                let gt = whole - (al >> 2);
                // An opaque window's pixel covers whole, whatever its bits say; a transparency of one step is opaque too (fluor's α 65535 has no Q14 form; main.rs `PARTIAL`).
                let tp = U::select(g2t | canvas, gt, ct);
                let tp = U::select(opaque | tp.lt(U::splat(2)), zero, tp);
                // A layered window's own entries (gpu.rs `eligible`): a pixel layer (bit 8), where a see-through pixel adds nothing though the layer is opaque (layered.rs `row`), and the black past its noise (bit 7), whose channels are nothing whatever the entry's pixels hold.
                let layer = (flags & U::splat(256)).ne(zero);
                let keep = U::from_mask((opaque & !layer) | canvas | !clear) & U::from_mask((flags & U::splat(128)).eq(zero));
                let cr = U::select(g2t, sub(hi & low), lo & low & keep);
                let cg = U::select(g2t, sub(lo >> 16), (lo >> 16) & keep);
                let cb = U::select(g2t, sub(lo & low), hi & low & keep);
                // The frontmost pixel that is not see-through gives the no-dither bit (a window of codes alone: fluor's, a canvas layer and a layered window's entries carry none); the frontmost window covering the pixel says whether it is absolute.
                let first = U::from_mask(p.3.eq(whole) & tp.ne(whole) & (flags & U::splat(4 | 16 | 128 | 256)).eq(zero));
                // Absolute (the entry's bit 1) to the word's bit 1, the panel's own codes (its bit 6) to bit 3, each only from the frontmost window covering the pixel.
                let absolute = U::from_mask((p.4 & U::splat(4)).eq(zero)) & ((flags & U::splat(2)) | ((flags >> 3) & U::splat(8)));
                let under = |a: U, c: U| a + (c.wrapping_mul(p.3) >> 14);
                (under(p.0, cr), under(p.1, cg), under(p.2, cb), p.3.wrapping_mul(tp) >> 14, p.4 | ((hi >> 16) & U::splat(1) & first) | absolute | U::splat(4))
            });
            let k1 = k + U::splat(1);
            ((q.0, q.1, q.2, q.3, q.4, k1), k1.lt(count) & q.3.ne(zero))
        };
        // WHY the pass count: the loop's own counter is an f32 (valhall::ssa `iterate`), exact to 2^24; the table's count ends the walk, and a display holds far fewer surfaces than that (gpu.rs `table_put` holds the count under it).
        let p = ssa::when(count.ne(zero), init, || ssa::iterate(1 << 24, init, |_, p| fold(p), |_, s| s));
        // WHY the selects: the windows' pixels are other processes', and a premultiplied pixel's channel at most its α's share is their invariant, not one the display can prove; a sum past the field's top is held at it, never an index past the light table.
        let top = |c: U| U::select(c.ge(low), low, c);
        let p = (top(p.0) | (top(p.1) << 16), top(p.2) | ((p.4 & U::splat(1)) << 16), U::from_mask((p.4 & U::splat(2)).ne(zero)), U::from_mask((p.4 & U::splat(8)).ne(zero)));
        // 0. The front, read here, after the walk, so its two words are not held across the loop.
        let (flo, fhi) = (ssa::load(slot::FRONT, at, 3, 0), ssa::load(slot::FRONT, at, 3, 4));
        // 2. Under the front: `PASS` sends the scene out whole, its own no-dither bit kept; else each channel the front's plus the scene's by what shows (Q14), the front's no-dither bit.
        let t = fhi >> 17;
        let pass = t.eq(U::splat(0x7FFF));
        let ch = |f: U, s: U| U::select(pass, s, f + (s.wrapping_mul(t) >> 14));
        let cr = ch(flo & low, p.0 & low);
        let cg = ch(flo >> 16, p.0 >> 16);
        let cb = ch(fhi & low, p.1 & low);
        let flag = U::select(pass, p.1 >> 16, fhi >> 16) & U::splat(1);
        // The frame alone (gpu_layout.rs `slot::SCREEN` bit 4 of its second word, the capture's job; owner, 2026-12-22, of a capture read back from a phase: the phases are the panel's own codes, the room, the brightness and the roll-off in them): the composed pixel as it stands before the present, its g2t codes and its no-dither bit, two words at `PHASE`, eight bytes a pixel, as NEON's capture leaves a row (main.rs `CAPTURE`).
        let cap: M = (ssa::uniform(slot::SCREEN, 1) & U::splat(16)).ne(zero);
        ssa::when(cap, (), || {
            ssa::store_at(slot::PHASE, at, 3, 0, cr | (cg << 16));
            ssa::store_at(slot::PHASE, at, 3, 4, cb | (flag << 16));
        });
        // 3. The present: an absolute window's own set only where nothing stands in front of it (the glass and the bars are the room's).
        ssa::when(!cap, (), || {
            let pr = Present { light: slot::PLIGHT, code: slot::PCODE, set: Words::Uniform(slot::SET), set_abs: Some(Words::Uniform(slot::SET_ABS)), blue: slot::BLUE, screen: slot::SCREEN };
            let word = present(&pr, [cr, cg, cb], flag, p.2.as_mask() & pass, p.3.as_mask() & pass, x, y);
            ssa::store_at(slot::PHASE, at, 2, 0, word);
        });
    });
    ssa::compile()
}
