//! The deck's present on the GPU (GPU-COMPOSE.md step 6; owner, 2026-12-05: "I said to do ALL of it on GPU and if we want to CPU layers that the GPU sees, sure fine but don't put the CPU in the final compose path"), recorded thru valhall::ssa on the host (build.rs) as the step 2 kernel is.
//! The CPU still draws the deck's layers (the canvas: the circles, the pucks, the scene; an open circle's front layer, its text; the wallpaper), each in the display's GPU block (gpu_layout.rs `deck_layout`), and the GPU composes them and presents every frame the deck shows: no NEON in the final compose path.
//! One invocation a pixel of the owed rect, 16 neighbouring pixels a warp, as the step 2 kernel. Each pixel, front to back:
//! 0. The front layer (the glass's edge, the hole's knockout, the bars), as the step 2 kernel reads it (gpu.rs `front_row`).
//! 1. The scene: the text layer on its rows (an open circle's text when one is up, on the deck what the map draws in front of it: its drop targets, main.rs `over_frame`) in front of a scrolled page's ring (its rows read at the scroll, 6.14) in front of the pucks' circles (the arrow table, docs/PUCK-LAYERS.md: each puck's square straight from its own memory, the smallest circle first) in front of the canvas, the wallpaper (when there is one) under all, each `under` the accumulator (draw.rs `under`, neon.rs `under2`: each channel the front's plus the back's times what the front leaves, (65535 − α), over 65535, rounded as `under2` rounds, held at 65535 as its saturating add holds it).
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

/// Every lane of `p` times `c` (Q15, at most 2^15), floored (docs/PUCK-LAYERS.md "The per-pixel test"): a lane under 2^16 times it stays under 2^31.
fn scale(p: (U, U), c: U) -> (U, U) {
    let f = U::splat(0xFFFF);
    let one = |x: U| x.wrapping_mul(c) >> 15;
    ((one(p.0 >> 16) << 16) | one(p.0 & f), (one(p.1 >> 16) << 16) | one(p.1 & f))
}

/// A puck's G2t16 pixel as loaded (word 0: B | G << 16, darkness; word 1: R | α << 16) to the canvas's light (R | G << 16, B | α << 16): each channel α less its darkness, as the canvas's bake (bake.rs `g2t_identity`).
/// WHY the hold at 0: the square is another process's memory, and a darkness above its α would borrow from the lane above; the CPU's bake saturates the same subtraction, so both give the same pixel.
fn light(p: (U, U)) -> (U, U) {
    let f = U::splat(0xFFFF);
    let a = p.1 >> 16;
    let sub = |d: U| U::select(a.lt(d), U::splat(0), a - d);
    (sub(p.1 & f) | sub(p.0 >> 16) << 16, sub(p.0 & f) | a << 16)
}

/// Bilinear between the four G2t16 pixels `tap` gives at (0, 0), (1, 0), (0, 1), (1, 1), `fu`, `fv` in 256ths, each lane its own sum (puck.rs `bilerp`, the CPU's): each read and added in turn, so four lane sums are live rather than four pixels.
fn bilerp(tap: impl Fn(u32, u32) -> (U, U), fu: U, fv: U) -> (U, U) {
    let c = U::splat(256);
    let f = U::splat(0xFFFF);
    let mut s = [U::splat(0); 4];
    for (a, b) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let wu = if a == 0 { c - fu } else { fu };
        let wv = if b == 0 { c - fv } else { fv };
        let w = wu.wrapping_mul(wv) >> 8;
        let q = tap(a, b);
        s[0] = s[0] + (q.0 & f).wrapping_mul(w);
        s[1] = s[1] + (q.0 >> 16).wrapping_mul(w);
        s[2] = s[2] + (q.1 & f).wrapping_mul(w);
        s[3] = s[3] + (q.1 >> 16).wrapping_mul(w);
    }
    ((s[1] >> 8) << 16 | s[0] >> 8, (s[3] >> 8) << 16 | s[2] >> 8)
}

/// Item `i` of the arrow table (gpu_layout.rs `ITEMS_AT`) at glass pixel (x, y), `under` the accumulator where its circle covers the pixel (docs/PUCK-LAYERS.md "An item", "The per-pixel test"): in its square's doubled coordinates from the centre q4 = X² + Y², the interior (q4 ≤ (d − 2)²) the square's pixel to the bit, the ring ((d − 2)² < q4 < d²) by fluor's linear ramp or its smoothstep (`curve`), nothing outside. The square's pixel one to one, or while the circle's size or turn differs from the square's, sampled bilinear thru the entry's transform; the plane's colour under it, then every lane by the coverage.
fn item(acc: (U, U), i: U, live: M, x: U, y: U, curve: U) -> (U, U) {
    use crate::gpu_layout::item as e;
    let w = |k: u32| ssa::load(slot::ITEMS, i << 4, 2, 4 * k as i16);
    let zero = U::splat(0);
    let one = U::splat(1);
    let (x0, y0, d, dd) = (w(e::X0), w(e::Y0), w(e::D), w(e::DD));
    // The pixel in the circle's square: below its corner wraps past d, so one unsigned compare a side.
    let (ii, jj) = (x - x0, y - y0);
    let xx = (ii << 1) + one - d;
    let yy = (jj << 1) + one - d;
    let q4 = xx.wrapping_mul(xx) + yy.wrapping_mul(yy);
    let hit = live & ii.lt(d) & jj.lt(d) & q4.lt(dd);
    ssa::when(hit, acc, || {
        let (base, side) = (w(e::SQUARE), w(e::SIDE));
        let rs: M = w(e::RESAMPLE).ne(zero);
        let px = |n: U| (ssa::load(slot::PUCKS, n, 3, 0), ssa::load(slot::PUCKS, n, 3, 4));
        // One to one: glass pixel (i, j) is the square's (i, j).
        let p = ssa::when(!rs, (zero, zero), || px(base + jj.wrapping_mul(side) + ii));
        // Resampled: (u, v) = origin + i · (cu, su) + j · (−su, cu), Q16; the four neighbours read where they lie in the square, else nothing (as the CPU's `draw_into`).
        let p = ssa::when(rs, p, || {
            let (u0, v0, cu, su) = (w(e::U0), w(e::V0), w(e::CU), w(e::SU));
            let u = u0 + ii.wrapping_mul(cu) - jj.wrapping_mul(su);
            let v = v0 + ii.wrapping_mul(su) + jj.wrapping_mul(cu);
            // The floor of a two's complement Q16 with no arithmetic shift: biased by 16 pixels, shifted, the bias taken off (exact from 16 pixels before the square's side on; anything further out lands past the side and reads nothing).
            let bias = U::splat(16 << 16);
            let iu = ((u + bias) >> 16) - U::splat(16);
            let iv = ((v + bias) >> 16) - U::splat(16);
            let (fu, fv) = ((u >> 8) & U::splat(255), (v >> 8) & U::splat(255));
            // WHY the bound: a pixel at the rim, or any while the square is stale, lands up to a pixel past the square's side (anywhere past it while turned); past it lies the slot's other square or a page the GPU's view does not map, whose read would end the job.
            let tap = |da: u32, db: u32| {
                let (a, b) = (iu + U::splat(da), iv + U::splat(db));
                let ok = a.lt(side) & b.lt(side);
                let q = px(U::select(ok, base + b.wrapping_mul(side) + a, base));
                (U::select(ok, q.0, zero), U::select(ok, q.1, zero))
            };
            bilerp(tap, fu, fv)
        });
        let it = under(light(p), (w(e::PLANE_LO), w(e::PLANE_HI)));
        // The ring's coverage, Q15: t = (d² − q4) · ⌊2^32 / (4d − 4)⌋ >> 17 (under 2^32 in the ring: d² − q4 < 4d − 4), or its smoothstep t²(3 − 2t) (t² < 2^30, then under 3 · 2^30); the interior whole. Both made, one chosen by a select.
        let t = (dd - q4).wrapping_mul(w(e::RECIP)) >> 17;
        let s = (t.wrapping_mul(t) >> 15).wrapping_mul(U::splat(3 << 15) - (t << 1)) >> 15;
        let ring = U::select(curve.ne(zero), s, t);
        let cov = U::select(w(e::INNER).ge(q4), U::splat(1 << 15), ring);
        under(acc, scale(it, cov))
    })
}

/// The kernel, compiled: with the pucks' circles (`items`, the arrow table's walk) or without.
/// Two kernels, not one: the walk keeps its loop's state and the pixel's place live across it, and the kernel with it peaks at about 54 registers (compose-check), past the 32 that leave the GPU its full count of threads a core, where the kernel without it peaks at 22. A job whose rect no circle reaches runs the one without (gpu.rs `deck`), so the deck's frames with no puck on them run as before.
pub fn record(items: bool) -> Compiled {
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
    // The text layer's rows (`TEXTB`): a warp on a row neither band names reads nothing of it (a row is one y across a warp, so the skip is the warp's).
    // WHY the two compares a band: they guard no memory (every row of the layer lies in the block) and change no pixel (the layer is clear on the rows no band names); they are the frame's cost alone, a whole glass of the deck's overlay being read for three discs at its edges otherwise (docs/PUCK-LAYERS.md "The deck's overlay").
    let rows_of = |b: U| y.ge(b & low) & y.lt(b >> 16);
    let text_here: M = text_on & (rows_of(ssa::uniform(slot::TEXTB, 0)) | rows_of(ssa::uniform(slot::TEXTB, 1)));
    ssa::when(x.lt(x1), (), || {
        // 0. The front.
        let (flo, fhi) = (ssa::load(slot::FRONT, at, 3, 0), ssa::load(slot::FRONT, at, 3, 4));
        // 1. The scene, front to back from an empty accumulator (AGENT.md "Compositing": opaque stops the walk): the text, the scrolled page's ring on its rows, the pucks' circles, the canvas, the wallpaper, each read only where what is in front of it still lets something thru (a warp whose pixels are all opaque reads nothing behind), and nothing of it where the front layer covers the pixel whole.
        // The ring: glass row y reads ring row y0 + (y − y0 + o) mod (y1 − y0), o in [0, y1 − y0), so the sum is under twice the band and one subtraction wraps it.
        let t = fhi >> 17;
        let empty = (zero, zero);
        let open = |a: (U, U)| (a.1 >> 16).lt(low);
        let in_ring: M = ring_on & y.ge(ry0) & y.lt(ry1);
        let p = ssa::when(t.ne(zero), empty, || {
            let acc = ssa::when(text_here, empty, || (ssa::load(slot::TEXT, at, 3, 0), ssa::load(slot::TEXT, at, 3, 4)));
            let acc = ssa::when(in_ring & open(acc), acc, || {
                let r = y - ry0 + ro;
                let hh = ry1 - ry0;
                let row = ry0 + U::select(r.ge(hh), r - hh, r);
                let i = row.wrapping_mul(w) + x;
                under(acc, (ssa::load(slot::RING, i, 3, 0), ssa::load(slot::RING, i, 3, 4)))
            });
            // The pucks' circles (docs/PUCK-LAYERS.md), front to back: the arrow table smallest first, each `under` what is in front, the walk ended where the accumulator is opaque (a circle's interior) or at the table's end; none read when the table is empty or the pixel already opaque.
            let acc = if !items {
                acc
            } else {
                let n_items = ssa::uniform(slot::ITEMN, 0);
                let curve = ssa::uniform(slot::ITEMN, 1);
                ssa::when(n_items.ne(zero) & open(acc), acc, || {
                    let (a0, a1, _) = ssa::iterate(
                        crate::gpu_layout::ITEMS_MAX,
                        (acc.0, acc.1, zero),
                        |_, (a0, a1, i)| {
                            let a = item((a0, a1), i, i.lt(n_items), x, y, curve);
                            let i1 = i + U::splat(1);
                            ((a.0, a.1, i1), i1.lt(n_items) & open(a))
                        },
                        |_, s| s,
                    );
                    (a0, a1)
                })
            };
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
