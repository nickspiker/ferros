//! The deck's present on the GPU (GPU-COMPOSE.md step 6; owner, 2026-12-05: "I said to do ALL of it on GPU and if we want to CPU layers that the GPU sees, sure fine but don't put the CPU in the final compose path"), recorded thru valhall::ssa on the host (build.rs) as the step 2 kernel is.
//! The CPU still draws the deck's layers (the canvas: the circles, the pucks, the scene; an open circle's front layer, its text; the wallpaper), each in the display's GPU block (gpu_layout.rs `deck_layout`), and the GPU composes them and presents every frame the deck shows: no NEON in the final compose path.
//! One invocation a pixel of the owed rect, 16 neighbouring pixels a warp, as the step 2 kernel. Each pixel, front to back:
//! 0. The front layer (the glass's edge, the hole's knockout, the bars), as the step 2 kernel reads it (gpu.rs `front_row`).
//! 1. The scene: an open circle's text (when one is up) in front of a scrolled page's ring (its rows read at the scroll, 6.14) in front of the canvas, the wallpaper (when there is one) under all, each `under` the accumulator (draw.rs `under`, neon.rs `under2`: each channel the front's plus the back's times what the front leaves, (65535 − α), over 65535, rounded as `under2` rounds, held at 65535 as its saturating add holds it).
//! 2. The scene under the front, as the step 2 kernel: `PASS` sends the scene out whole; else each channel the front's plus the scene's by what still shows (Q14), the front's no-dither bit.
//! 3. The present (gpu_kernel.rs `present`, the room's set alone): the light, the matrix, the roll-off on the pixel's norm, the code, the dither, the pack.
//!
//! No Porter-Duff over: `under` only, front to back (AGENT.md "Compositing"). Each phase word is written once by one job.

use crate::gpu_kernel::{present, Present, Words};
use crate::gpu_layout::dslot as slot;
use valhall::ssa::{self, Compiled, F, M, U};

/// `front` (R | G << 16, B | α << 16) in front of `back` (the same), `under`: each channel f + b · (65535 − α_f) / 65535, rounded as neon.rs `under2` ((x + (x >> 16) + 2^15) >> 16), held at 65535. WHY the hold: `under2`'s add saturates, and the GPU's words follow NEON's; premultiplied layers sum to at most one whole, so it binds only on a rounding.
fn under(front: (U, U), back: (U, U)) -> (U, U) {
    let low = U::splat(0xFFFF);
    let room = low - (front.1 >> 16);
    let one = |f: U, b: U| {
        let x = b.wrapping_mul(room);
        let s = f + ((x + (x >> 16) + U::splat(0x8000)) >> 16);
        U::select(s.ge(U::splat(0x1_0000)), low, s)
    };
    (one(front.0 & low, back.0 & low) | one(front.0 >> 16, back.0 >> 16) << 16, one(front.1 & low, back.1 & low) | one(front.1 >> 16, back.1 >> 16) << 16)
}

/// The kernel, compiled.
pub fn record() -> Compiled {
    ssa::begin();
    ssa::reserve(slot::RESERVED);
    ssa::uniform_slots(64);
    let gid = ssa::gid();
    let low = U::splat(0xFFFF);
    // Where this invocation is, as the step 2 kernel works it out (gpu_kernel.rs `record`).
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
    let layers = ssa::uniform(slot::LAYERS, 0);
    let zero = U::splat(0);
    let text_on: M = (layers & U::splat(1)).ne(zero);
    let wall_on: M = (layers & U::splat(2)).ne(zero);
    let ring_on: M = (layers & U::splat(4)).ne(zero);
    let (cox, coy) = (ssa::uniform(slot::CANVAS_OFF, 0), ssa::uniform(slot::CANVAS_OFF, 1));
    // The screen's height: the canvas ring's rows.
    let hgt = ssa::uniform(slot::LAYERS, 1);
    let (rb, ro) = (ssa::uniform(slot::RINGB, 0), ssa::uniform(slot::RINGB, 1));
    let (ry0, ry1) = (rb & low, rb >> 16);
    ssa::when(x.lt(x1), (), || {
        // 0. The front.
        let (flo, fhi) = (ssa::load(slot::FRONT, at, 3, 0), ssa::load(slot::FRONT, at, 3, 4));
        // 1. The scene, front to back from an empty accumulator (AGENT.md "Compositing": opaque stops the walk): the text, the scrolled page's ring on its rows, the canvas, the wallpaper, each read only where what is in front of it still lets something thru (a warp whose pixels are all opaque reads nothing behind), and nothing of it where the front layer covers the pixel whole.
        // The ring: glass row y reads ring row y0 + (y − y0 + o) mod (y1 − y0), o in [0, y1 − y0), so the sum is under twice the band and one subtraction wraps it.
        let t = fhi >> 17;
        let empty = (zero, zero);
        let open = |a: (U, U)| (a.1 >> 16).lt(low);
        let in_ring: M = ring_on & y.ge(ry0) & y.lt(ry1);
        let p = ssa::when(t.ne(zero), empty, || {
            let acc = ssa::when(text_on, empty, || (ssa::load(slot::TEXT, at, 3, 0), ssa::load(slot::TEXT, at, 3, 4)));
            let acc = ssa::when(in_ring & open(acc), acc, || {
                let r = y - ry0 + ro;
                let hh = ry1 - ry0;
                let row = ry0 + U::select(r.ge(hh), r - hh, r);
                let i = row.wrapping_mul(w) + x;
                under(acc, (ssa::load(slot::RING, i, 3, 0), ssa::load(slot::RING, i, 3, 4)))
            });
            // The canvas a ring at an offset (6.15): screen (x, y) reads canvas ((x + ox) mod W, (y + oy) mod H), each sum under twice its side, so one subtraction wraps it.
            let acc = ssa::when(open(acc), acc, || {
                let (cx, cy) = (x + cox, y + coy);
                let cx = U::select(cx.ge(w), cx - w, cx);
                let cy = U::select(cy.ge(hgt), cy - hgt, cy);
                let ci = cy.wrapping_mul(w) + cx;
                under(acc, (ssa::load(slot::CANVAS, ci, 3, 0), ssa::load(slot::CANVAS, ci, 3, 4)))
            });
            ssa::when(wall_on & open(acc), acc, || under(acc, (ssa::load(slot::WALL, at, 3, 0), ssa::load(slot::WALL, at, 3, 4))))
        });
        // 2. Under the front: `PASS` sends the scene out whole (the canvas's fourth lane is its α, not flags: dithered); else each channel the front's plus the scene's by what shows (Q14), the front's no-dither bit.
        let pass = t.eq(U::splat(0x7FFF));
        let ch = |f: U, s: U| U::select(pass, s, f + (s.wrapping_mul(t) >> 14));
        let cr = ch(flo & low, p.0 & low);
        let cg = ch(flo >> 16, p.0 >> 16);
        let cb = ch(fhi & low, p.1 & low);
        let flag = U::select(pass, zero, (fhi >> 16) & U::splat(1));
        // 3. The present, the room's set.
        let pr = Present { light: slot::PLIGHT, code: slot::PCODE, set: Words::Uniform(slot::SET), set_abs: None, blue: slot::BLUE, screen: slot::SCREEN };
        let word = present(&pr, [cr, cg, cb], flag, M::splat(false), x, y);
        ssa::store_at(slot::PHASE, at, 2, 0, word);
    });
    ssa::compile()
}
