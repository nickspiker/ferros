//! The keyboard's keys and their labels on the GPU in one step (docs/GPU.md "The keys"; owner, 2026-12-11: "keys on the GPU in the same step"), recorded with valhall's ssa as the lettering kernel is.
//! One invocation a pixel of the keyboard's rect, 16 neighbouring pixels a warp. A pixel finds its key as crates/honeycomb's `nearest` does (the nearest centre of its row and the row below, the column's sag undone, no walk over the keys) and its distance inside that key's edge; the key's face, its bevel's line and the black surround come from that distance, the label from the face's table (gpu_letters.rs `coverage_at`), and the pixel is written once: the label in front of the key in front of the surround, `under` only.
//! The CPU writes what changes with the keyboard: a record a key (its colours, its sides, its label's scale), the labels' glyphs and columns, and two numbers a column (the sag, the surround's top). Nothing here walks the keys or takes a root.
//! As honeycomb measures, the sides and the caps are taken with the sag undone, and the bar's foot is its column's distance down to the circle, as the CPU's draw covers it.

use crate::gpu_deck::{scale, under};
use crate::gpu_layout::{key, kslot as slot};
use crate::gpu_letters::coverage_at;
use valhall::ssa::{self, Compiled, F, U};

/// √3 / 2: a cap's distance from its rise.
const HALF_SQRT3: f32 = 0.866_025_4;
/// The shift mark's half base over its height, as honeycomb draws it (37/64, 1 / √3 to its 6 bits).
const MARK_SLOPE: f32 = 37. / 64.;

/// A pixel's share of a shape whose edge lies `d` pixels inside the pixel's centre: a pixel's ramp across the edge, eased, as the letters' (gpu_letters.rs `coverage`).
/// WHY the hold: the share's own range, nothing half a pixel outside the edge and whole half a pixel inside; the ease has no slope at either end, so the held ramp joins it with none.
fn share(d: F) -> F {
    let t = (d + 0.5).max(F::splat(0.)).min(F::splat(1.));
    t * t * (F::splat(3.) - t - t)
}

/// A share as Q15 of whole, at most 2^15 by `share`'s hold: what `scale` takes.
fn q15(v: F) -> U {
    (v * (1 << 15) as f32).to_u32()
}

/// The kernel that draws the keyboard into its layer.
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
    let x = x0 + (colb << 4) + (gid & U::splat(15));
    let y = y0 + row;
    let screen = ssa::uniform(slot::SCREEN, 0);
    let at = y.wrapping_mul(screen) + x;
    ssa::when(x.lt(x1), (), || {
        let f = |s: u8, w: u8| F::from_bits(ssa::uniform(s, w));
        let (px, ipx, py, ipy) = (f(slot::PITCH_X, 0), f(slot::PITCH_X, 1), f(slot::PITCH_Y, 0), f(slot::PITCH_Y, 1));
        let (cy0, a, bar1) = (f(slot::TOP, 0), f(slot::TOP, 1), f(slot::FOOT, 0));
        let (fx, fy) = (F::from_u32(x) + 0.5, F::from_u32(y) + 0.5);
        let sag = F::from_bits(ssa::load(slot::COLT, x, 3, 0));
        let top = F::from_bits(ssa::load(slot::COLT, x, 3, 4));
        let uy = fy - sag;
        // The point's row and the row below, the bar's cells row 4.
        // WHY the two ends: above the top row's centre line there is no row over it, below the bar's cells' none under; the point is the end row's (honeycomb `nearest`).
        let rf = ((uy - cy0) * ipy).floor();
        let (zero, last_row) = (F::splat(0.), F::splat(4.));
        let half_px = px * 0.5;
        // A row's nearest key: its row, its column, and the point's place from its centre.
        // WHY the column's two ends: a row's end key owns the margin beyond it, where a column's number would name no key (honeycomb `near`).
        let near = |r: F| {
            let ru = r.to_u32();
            let odd = F::from_u32(ru & U::splat(1));
            let ox = odd * half_px;
            let c = ((fx - ox) * ipx).floor().max(zero).min(F::splat(9.) - odd);
            (ru, c.to_u32(), fx - (ox + half_px + c * px), uy - (cy0 + r * py))
        };
        let p = near(rf.max(zero).min(last_row));
        let q = near((rf + 1.).max(zero).min(last_row));
        let take = (q.2 * q.2 + q.3 * q.3).lt(p.2 * p.2 + p.3 * p.3);
        let (ru, c, dx, dy) = (U::select(take, q.0, p.0), U::select(take, q.1, p.1), F::select(take, q.2, p.2), F::select(take, q.3, p.3));
        let k = ru.wrapping_mul(U::splat(10)) - (ru >> 1) + c;
        let bar = ru.eq(U::splat(4));
        let word = |n: i16| ssa::load(slot::KEYS, k, 6, 4 * n);
        // How far inside the key's edge: the least of its sides', its cap's and, for the bar, its foot's. The least of a convex shape's half planes is its edge distance; it constrains nothing.
        let (sl, sr) = (fx - F::from_bits(word(key::LEFT)), F::from_bits(word(key::RIGHT)) - fx);
        let side = sl.min(sr);
        let rise = F::select(bar, -dy, dy.abs());
        let cap = a - (dx.abs() * 0.5 + rise * HALF_SQRT3);
        // A hex has no foot: a distance no side or cap reaches, so the least is never it.
        let foot = F::select(bar, bar1 - uy, F::splat(1e9));
        let d = side.min(cap).min(foot);
        // The bevel's line by the side the point is nearest: the sides the half light (left) and the half shadow (right); a cap rising to the right the top-left light, falling the half light; a hex's lower caps and the bar's foot the half shadow left of the key's middle and the bottom-right shadow right of it (honeycomb `hex`, `bar_shape`).
        let left = sl.lt(sr);
        let on_side = side.lt(cap.min(foot));
        let down = U::select_mask(bar, foot.lt(cap), dy.ge(zero));
        let n = |v: u32| U::splat(v);
        let line = U::select(on_side, U::select(left, n(1), n(2)), U::select(down, U::select(left, n(2), n(3)), U::select(dx.lt(zero), n(0), n(1))));
        let li = (k << 3) + line + U::splat(key::LINES as u32 / 2);
        let line = (ssa::load(slot::KEYS, li, 3, 0), ssa::load(slot::KEYS, li, 3, 4));
        // The line is the first pixel inside the edge: whole to a pixel in, gone half a pixel past that. In front of the face, then the two by the key's share of the pixel.
        let lit = under(scale(line, q15(F::splat(1.) - share(d - 1.))), (word(key::FACE), word(key::FACE + 1)));
        let keyed = scale(lit, q15(share(d)));
        // The black surround: nothing of light, α the pixel's share below the surround's top in its column.
        let surround = scale((U::splat(0), U::splat(0xFFFF_0000)), q15(share(fy - top)));
        // The label, at its key's scale, from the row's columns; and the shift's mark, an upright triangle: the least of its foot's and its two sides' distances.
        let label = coverage_at(x, y, ru.wrapping_mul(screen) + x, F::from_bits(word(key::TPP)), F::from_bits(word(key::GAIN)));
        let ink = scale((word(key::LABEL), word(key::LABEL + 1)), q15(label));
        let (mx, my, mh) = (f(slot::MARK, 0), f(slot::MARK, 1), f(slot::MARK_SIZE, 0));
        let half_h = mh * 0.5;
        let md = (my + half_h - fy).min(((fy - (my - half_h)) * MARK_SLOPE - (fx - mx).abs()) * HALF_SQRT3);
        let mark = scale((ssa::uniform(slot::MARK_COLOUR, 0), ssa::uniform(slot::MARK_COLOUR, 1)), q15(share(md)));
        let out = under(mark, under(ink, under(keyed, surround)));
        ssa::store_at(slot::OUT, at, 3, 0, out.0);
        ssa::store_at(slot::OUT, at, 3, 4, out.1);
    });
    ssa::compile()
}
