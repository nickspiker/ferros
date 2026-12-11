//! Lettering on the GPU from a face's table of signed distances (docs/GPU.md "The glyph tables"; owner, 2026-12-11: "we should be able to just sample away", and "do that for the text, wherever or everywhere or however you want"), recorded thru valhall::ssa on the host as the deck's kernel is.
//! One invocation a pixel of a run's rect, 16 neighbouring pixels a warp. A run is glyphs on one line; each pixel column lies in one glyph's pen slot (`tslot::COLS`, written by the CPU when the words change), and the pixel reads that glyph and the one to each side of it, since a glyph's ink and its margin reach into its neighbours' slots.
//! Where two glyphs overlap the larger distance is taken (owner, 2026-12-11, of kerned letters: "Just set to max of the two"): the larger of two shapes' signed distances is their union's, exact outside both.
//! Each pixel is written once by one invocation, whatever overlaps.

use crate::gpu_deck::{scale, under};
use crate::gpu_layout::tslot as slot;
use valhall::ssa::{self, Compiled, F, U};

/// The letters' coverage at glass pixel (x, y), column `col` of its run, 0 to 1.
/// The page's value v is the distance from the edge, 0 at the span outside and 1 at the span inside, so (v − 1/2) by the scale's second word is the distance in pixels, and the coverage is a pixel's ramp across the edge, eased: t² (3 − 2t) of the ramp held to 0 and 1.
/// WHY the hold: it is the coverage's own range, nothing a pixel further out and whole a pixel further in; the ease has no slope at either end, so the held ramp joins it with none (C1).
pub fn coverage(x: U, y: U, col: U) -> F {
    coverage_at(x, y, col, F::from_bits(ssa::uniform(slot::SCALE, 0)), F::from_bits(ssa::uniform(slot::SCALE, 1)))
}

/// `coverage` with the scale handed in (`tpp` texels a pixel, `gain` the page's value to pixels of distance), for a kernel whose letters are not all one size (gpu_keys.rs: a key's label at its key's size). It reads the same slots for the columns, the records and the page.
pub fn coverage_at(x: U, y: U, col: U, tpp: F, gain: F) -> F {
    let first = ssa::load(slot::COLS, col, 1, 0) & U::splat(0xFFFF);
    let (px, py) = (F::from_u32(x) + 0.5, F::from_u32(y) + 0.5);
    let half = F::splat(0.5);
    let mut v = F::splat(0.);
    for k in 0..3 {
        let g = first + U::splat(k);
        let w = |n: i16| F::from_bits(ssa::load(slot::GLYPHS, g, 5, 4 * n));
        let (left, top, bx, by, bw, bh) = (w(0), w(1), w(2), w(3), w(4), w(5));
        // The pixel's place in the page, held to the glyph's own box.
        // WHY the hold: past the box lie other glyphs' boxes; the box's outermost texels are the margin's, the span outside, so a place held to them reads as no ink, which is what a pixel outside the box is.
        let s = ((px - left) * tpp + bx).max(bx + half).min(bx + bw - half);
        let t = ((py - top) * tpp + by).max(by + half).min(by + bh - half);
        v = v.max(ssa::sample(slot::PAGE, s, t, 0));
    }
    let t = ((v - half) * gain + half).max(F::splat(0.)).min(F::splat(1.));
    t * t * (F::splat(3.) - t - t)
}

/// The kernel that letters a run into a layer: the letters in the run's colour, in front of what the layer holds there (`under`, front to back).
pub fn record() -> Compiled {
    ssa::begin();
    ssa::reserve(slot::RESERVED);
    ssa::uniform_slots(64);
    let gid = ssa::gid();
    let low = U::splat(0xFFFF);
    // Where this invocation is, as the deck's kernel works it out.
    let b = gid >> 4;
    let blocks = ssa::uniform(slot::GRID, 0);
    let inv = F::from_bits(ssa::uniform(slot::GRID, 1));
    let row = ((F::from_u32(b) + F::splat(0.5)) * inv).floor().to_u32();
    let colb = b - row.wrapping_mul(blocks);
    let (r0, r1) = (ssa::uniform(slot::RECT, 0), ssa::uniform(slot::RECT, 1));
    let (x0, y0, x1) = (r0 & low, r0 >> 16, r1 & low);
    let col = (colb << 4) + (gid & U::splat(15));
    let x = x0 + col;
    let y = y0 + row;
    let at = y.wrapping_mul(ssa::uniform(slot::SCREEN, 0)) + x;
    ssa::when(x.lt(x1), (), || {
        // The coverage as Q15 of whole; it is 0 to 1 by `coverage`'s hold, so the product is within `scale`'s proof.
        let c = (coverage(x, y, col) * (1 << 15) as f32).to_u32();
        let ink = scale((ssa::uniform(slot::COLOUR, 0), ssa::uniform(slot::COLOUR, 1)), c);
        let out = under(ink, (ssa::load(slot::OUT, at, 3, 0), ssa::load(slot::OUT, at, 3, 4)));
        ssa::store_at(slot::OUT, at, 3, 0, out.0);
        ssa::store_at(slot::OUT, at, 3, 4, out.1);
    });
    ssa::compile()
}
