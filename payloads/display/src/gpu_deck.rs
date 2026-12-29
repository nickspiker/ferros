//! The deck's present on the GPU (GPU-COMPOSE.md step 6; owner, 2026-12-05: "I said to do ALL of it on GPU and if we want to CPU layers that the GPU sees, sure fine but don't put the CPU in the final compose path"), recorded thru valhall::ssa on the host (build.rs) as the step 2 kernel is.
//! The CPU still draws the deck's layers (the canvas: the circles, the pucks, the scene; an open circle's front layer, its text; the wallpaper), each in the display's GPU block (gpu_layout.rs `deck_layout`), and the GPU composes them and presents every frame the deck shows: no NEON in the final compose path.
//! One invocation a pixel of the owed rect, 16 neighbouring pixels a warp, as the step 2 kernel. Each pixel, front to back:
//! 0. The front layer (the glass's edge, the hole's knockout, the bars), as the step 2 kernel reads it (gpu.rs `front_row`).
//! 1. The scene: the input windows docked under the deck on their rows (the system keyboard, baked by the CPU into a layer of its own: main.rs `dock_bake`) in front of the text layer on its rows (an open circle's text when one is up, on the deck what the map draws in front of it: its drop targets, main.rs `over_frame`) in front of a scrolled page's ring (its rows read at the scroll, 6.14) in front of the pucks' circles (the arrow table, docs/PUCK-LAYERS.md: each puck's square straight from its own memory, the smallest circle first; under a square that came with a fill, the fill worked out at the pixel, `fill`, in place of the plane's colour) in front of the canvas, the wallpaper (when there is one) under all, each `under` the accumulator (draw.rs `under`, neon.rs `under2`: each channel the front's plus the back's times what the front leaves, (65535 − α), over 65535, rounded as `under2` rounds, held at 65535 as its saturating add holds it).
//! 2. The scene under the front, as the step 2 kernel: `PASS` sends the scene out whole; else each channel the front's plus the scene's by what still shows (Q14), the front's no-dither bit.
//! 3. The present (gpu_kernel.rs `present`, the room's set alone): the light, the matrix, the roll-off on the pixel's norm, the code, the dither, the pack.
//!
//! No Porter-Duff over: `under` only, front to back (AGENT.md "Compositing"). Each phase word is written once by one job.

use crate::gpu_kernel::{present, Present, Words};
use crate::gpu_layout::dslot as slot;
use valhall::ssa::{self, Compiled, F, M, U};

/// `front` (R | G << 16, B | α << 16) in front of `back` (the same), `under`, fluor's kernel at 16 bits (fluor's README, "Front to back compositing"): each channel f + (b · (65536 − α_f) >> 16), floored by the shift, a plain add.
/// One whole is 65536 and a field's 65535 is the marker for it (owner, 2026-12-14: "256 is fully opaque ... there's a reason 255 isn't quite opaque"): an opaque front leaves 1 of 65536, and a lane under 65536 times 1 is nothing after the shift, so the back adds nothing with no compare; an empty front leaves the back as it is.
/// No hold, by fluor's floor proof: a premultiplied front has f at most α_f, and floor(65535 · (65536 − α_f) / 65536) is 65535 − α_f, so a lane never passes 65535 and nothing carries into its neighbour. A front that breaks f at most α_f (no layer the display makes does) gets a wrong colour in that pixel and nothing more.
/// Until 2026-12-14 it was 65535 − α_f, a divide by 65535 rounded ((x + (x >> 16) + 2^15) >> 16) and a hold at 65535: 80 to 181 more words a kernel, 6 to 12 in 100 of the instructions a pixel (tools/compose-check's count).
pub fn under(front: (U, U), back: (U, U)) -> (U, U) {
    let low = U::splat(0xFFFF);
    let room = U::splat(0x1_0000) - (front.1 >> 16);
    let one = |f: U, b: U| f + (b.wrapping_mul(room) >> 16);
    (one(front.0 & low, back.0 & low) | one(front.0 >> 16, back.0 >> 16) << 16, one(front.1 & low, back.1 & low) | one(front.1 >> 16, back.1 >> 16) << 16)
}

/// Every lane of `p` times `c` (Q15, at most 2^15), floored (docs/PUCK-LAYERS.md "The per-pixel test"): a lane under 2^16 times it stays under 2^31.
pub fn scale(p: (U, U), c: U) -> (U, U) {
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

/// Fill entry `i` (gpu_layout.rs `fill`, a week spiral: ferros_puck::fill) at (fx, fy) from its square's centre, square pixels: the canvas's opaque pixel there (R | G << 16, B | α << 16). `WeekSpiral::px` on the GPU, step for step (owner, 2026-12-10: "should all be one function with a nice peak … fold and make a thin V that's one pixel wide so every op goes thru the same, then any negatives end up being black", "Then we twirl it").
/// Every line is a peak 1 − e, e its squared distance over its squared half width, held at 1 (the fold: nothing past the half width); the lines share a colour, so what shows thru them all is the product of their e's. Reads the entry's words and nothing else: a puck's numbers reach no address.
pub fn fill(i: U, fx: F, fy: F) -> (U, U) {
    use crate::gpu_layout::{fill as f, FILLS_WORD};
    let w = |k: u32| ssa::load(slot::ITEMS, (i << 5) + U::splat(FILLS_WORD), 2, 4 * k as i16);
    let wf = |k: u32| F::from_bits(w(k));
    let one = F::splat(1.);
    let zero = U::splat(0);
    let low = U::splat(0xFFFF);
    // A line's e from the cosine and sine of the angle off it: (1 − cos) · gain as sin² / (1 + cos), which keeps its bits where the cosine is a rounding from 1 (ferros_puck::fill `off`); nothing on the far half of the turn, where 1 + cos reaches 0.
    let off = |c: F, s: F, gain: F| F::select(c.gt(F::splat(0.)), (s * s * gain * (one + c).rcp_estimate()).min(one), one);
    let q = fx * fx + fy * fy;
    let (hole2, rim2) = (wf(f::HOLE2), wf(f::RIM2));
    // The two circles, no root: (ρ² − R²)² / 4R² is (ρ − R)² to a part in R.
    let (dh, dr) = (q - hole2, q - rim2);
    let eh = (dh * dh * wf(f::KH)).min(one);
    let er = (dr * dr * wf(f::KR)).min(one);
    let in_hole: M = q.lt(hole2);
    let spiral: M = !(in_hole | q.gt(rim2));
    // The hole's ground and the ring's, their light a quadratic in w; a warp wholly on the spiral makes neither.
    let (thru, g0, g1) = ssa::when(!spiral, (one, zero, low << 16), || {
        let t = (q.sqrt() - wf(f::RIM)) * wf(f::PER_RING);
        let wg = F::select(in_hole, one - q * wf(f::PER_HOLE2), t * t);
        // WHY the mask: a ground's numbers are the puck's, any bits, and a lane past 16 bits would carry into its neighbour's.
        let l = |c: u32| (wg.mul_add(wg.mul_add(wf(f::G + 6 + c), wf(f::G + 3 + c)), wf(f::G + c))).to_u32() & low;
        (F::select(in_hole, eh, er), l(0) | l(1) << 16, l(2) | low << 16)
    });
    // The spiral: the seven rays and the twirled line on black, between the hole and the rim.
    let thru = ssa::when(spiral, thru, || {
        // The pixel's direction from the centre as the cosine and sine of its angle clockwise from up; ρ is at least the hole's radius here.
        let per_rho = q.rsq_estimate();
        let rho = q * per_rho;
        let (nx, ny) = (-fy * per_rho, fx * per_rho);
        // The rays: the direction turned back by the rays' turn, to its seventh power; 2 (1 − cos 7θ) is (7θ)² near a ray.
        let (rc, rs) = (wf(f::RC), wf(f::RS));
        let (a, b) = (nx * rc + ny * rs, ny * rc - nx * rs);
        let (a2, b2) = (a * a - b * b, (a + a) * b);
        let (a3, b3) = (a2 * a - b2 * b, a2 * b + b2 * a);
        let (a4, b4) = (a2 * a2 - b2 * b2, (a2 + a2) * b2);
        let ed = off(a3 * a4 - b3 * b4, a3 * b4 + b3 * a4, q * wf(f::KD));
        // The twirl: the turn at this radius, its nearest whole taken off, a quarter of its angle thru the two polynomials, doubled twice.
        let v = wf(f::TURN) - rho * wf(f::PER_THICK);
        let t = v - (v + 0.5).floor();
        let xq = t * core::f32::consts::FRAC_PI_2;
        let x2 = xq * xq;
        let poly = |k: &[f32; 5]| x2.mul_add(x2.mul_add(x2.mul_add(x2.mul_add(F::splat(k[4]), F::splat(k[3])), F::splat(k[2])), F::splat(k[1])), F::splat(k[0]));
        let (c, s) = (poly(&COS), xq * poly(&SIN));
        let (c, s) = (c * c - s * s, (c + c) * s);
        let (c, s) = (c * c - s * s, (c + c) * s);
        let es = off(c * nx - s * ny, c * ny + s * nx, wf(f::KS));
        ed * es * eh * er
    });
    // The lines' coverage, Q15, held at whole.
    // WHY the hold: rounding can carry a cosine an ulp past 1 and so an e under 0, and the numbers are a puck's, any bits at all; `scale`'s product is proven only to 2^15.
    let c = ((one - thru) * (1 << 15) as f32).to_u32();
    let c = U::select(c.ge(U::splat(1 << 15)), U::splat(1 << 15), c);
    under(scale((w(f::LINE_LO), w(f::LINE_HI)), c), (g0, g1))
}

/// A quarter angle's cosine and sine as polynomials in x² (ferros_puck::fill `COS`, `SIN`, the same numbers: build.rs links no puck crate).
const COS: [f32; 5] = [1., -1. / 2., 1. / 24., -1. / 720., 1. / 40320.];
const SIN: [f32; 5] = [1., -1. / 6., 1. / 120., -1. / 5040., 1. / 362880.];

/// Item `i` of the arrow table (gpu_layout.rs `ITEMS_AT`) at glass pixel (x, y), `under` the accumulator where its circle covers the pixel (docs/PUCK-LAYERS.md "An item"): the pixel's centre against the circle's own centre and radius, placed to a 256th of a pixel; whole a pixel and more inside the edge, by fluor's linear ramp or its smoothstep (`curve`) across the last pixel, nothing outside. The inside always thru the sampler and the entry's transform; the plane's colour under it, then every lane by the coverage.
fn item(acc: (U, U), i: U, live: M, x: U, y: U, curve: U, fills: bool) -> (U, U) {
    use crate::gpu_layout::item as e;
    let w = |k: u32| ssa::load(slot::ITEMS, i << 4, 2, 4 * k as i16);
    let zero = U::splat(0);
    let one = U::splat(1);
    let (at, side) = (w(e::AT), w(e::D));
    let (x0, y0, d) = (at & U::splat(0xFFFF), at >> 16, side & U::splat(0xFFFF));
    // The pixel in the circle's square: below its corner wraps past d, so one unsigned compare a side.
    let (ii, jj) = (x - x0, y - y0);
    // The pixel's centre from the circle's, in the circle's units (2^-s of a pixel; the kind word holds s − 1): whole numbers, no float and no root (owner, 2026-12-13: "I'd perfer not to do anything float"; docs/PUCK-LAYERS.md "The per-pixel test"). Two's complement, every step modulo 2^32: e = R² − q, R² the entry's own word, is in the circle where it is under the side's whole word (the window's top), which gpu_layout.rs `item_room` proves for every pixel of the glass the square holds, at radii where q itself is far past 2^32.
    let kind = w(e::RESAMPLE);
    let half = kind >> e::HALF_AT & U::splat(e::HALF_MASK);
    let xx = ((ii << 1) + one).shl_by(half) - w(e::CX);
    let yy = ((jj << 1) + one).shl_by(half) - w(e::CY);
    let ee = w(e::RR) - (xx.wrapping_mul(xx) + yy.wrapping_mul(yy));
    let hit = live & ii.lt(d) & jj.lt(d) & ee.lt(side);
    ssa::when(hit, acc, || {
        // The display's own buffer at the circle's size (gpu_layout.rs `item::OWN`): the canvas's pixel as it is.
        let own: M = (kind & U::splat(e::OWN)).ne(zero);
        // Every circle's inside is read thru the sampler, always, at rest and moving alike (owner, 2026-12-13: "Force all thru the sampler always"): one path. A buffer drawn for this very circle has the transform of no change, and each pixel's place is then a texel's centre, which the sampler gives back as it is.
        // (u, v) = origin + i · (cu, su) + j · (−su, cu), Q16, the buffer's pixel index (`item_place`), a texel's centre a half past it; made a float only for the sampler, which takes its place as one; read thru the GPU's sampler from the square where it lies (owner, 2026-12-11: "could we point the item interior at the last known good map that's padded to make our sampler happy and always keep it pointed so we can throw the deck items around and not worry about the buffer?").
        // The item's own texture (gpu_layout.rs `TEX_FIRST` + i, its plane the square: gpu.rs `deck` writes both before the job) and the one sampler: in texels, a place past the square's side reading the side's own pixel, so no read leaves the square whatever the transform.
        // The filter is valhall's `tex::linear`, the Pro's own (docs/GPU.md); a channel comes back as its 16 bits over 65535, and goes back to 16 bits rounded.
        let (u0, v0, cu, su) = (w(e::U0), w(e::V0), w(e::CU), w(e::SU));
        let u = u0 + ii.wrapping_mul(cu) - jj.wrapping_mul(su);
        let v = v0 + ii.wrapping_mul(su) + jj.wrapping_mul(cu);
        let q16 = 1. / (1u32 << 16) as f32;
        let p = {
            let c = ssa::sample4(U::splat(crate::gpu_layout::TEX_HANDLE) + (i << 16), F::from_i32(u) * q16 + 0.5, F::from_i32(v) * q16 + 0.5);
            let q = |f: F| (f * 65535. + 0.5).to_u32();
            (q(c[0]) | q(c[1]) << 16, q(c[2]) | q(c[3]) << 16)
        };
        // A puck's square is darkness, turned to light; the display's own buffer is the canvas's pixel already (its four channels in the canvas's order, so the sampler's four are too).
        let lit = light(p);
        let lit = (U::select(own, p.0, lit.0), U::select(own, p.1, lit.1));
        // Under the square's pixel: the plane's colour, or the item's fill at the pixel's place in the square (`fills`: the kernel that works fills out).
        let plane = (w(e::PLANE_LO), w(e::PLANE_HI));
        let ground = if !fills {
            plane
        } else {
            ssa::when((kind & U::splat(e::FILLED)).ne(zero), plane, || {
                // The place as the square's pixel index, Q16, thru the entry's transform (as the read above).
                let off = F::from_bits(ssa::load(slot::ITEMS, (i << 5) + U::splat(crate::gpu_layout::FILLS_WORD), 2, 4 * crate::gpu_layout::fill::OFF as i16));
                fill(i, F::from_i32(u) * q16 + off, F::from_i32(v) * q16 + off)
            })
        };
        let it = under(lit, ground);
        // The ring's coverage, Q15 (docs/PUCK-LAYERS.md "The per-pixel test", in the circle's units): linear in the squared distance across the one-pixel ring, t = e · ⌊2^32 / (W (2R − W))⌋ >> 17 (the product under 2^32 in the ring, where e is under the divisor), or its smoothstep t²(3 − 2t) (t² < 2^30, then under 3 · 2^30); the interior, e at least the ring's W (2R − W) (the entry's `RING`), whole. Both made, one chosen by a select. W is a pixel, 2^s.
        let t = ee.wrapping_mul(w(e::RECIP)) >> 17;
        let s = (t.wrapping_mul(t) >> 15).wrapping_mul(U::splat(3 << 15) - (t << 1)) >> 15;
        let ring = U::select(curve.ne(zero), s, t);
        let cov = U::select(ee.ge(w(e::RING)), U::splat(1 << 15), ring);
        // How much of the circle shows (`item::WHOLE_AT`, Q15: whole but in a flight to or from an open page): the coverage by it, both at most 2^15, so the product is under 2^31.
        under(acc, scale(it, cov.wrapping_mul(kind >> e::WHOLE_AT) >> 15))
    })
}

/// Glow `g` of the table (gpu_layout.rs `GLOWS_WORD`, `glow`) at glass pixel (x, y), `under` the accumulator where the pixel lies past its circle's edge and inside its reach: draw.rs `glow_log` at the pixel.
/// In half pixels from the circle's centre the pixel is D away, and q4 = (D − radius)(D + radius) is four times `glow_log`'s q: in f32 by the difference, not as D² − radius², so the edge is placed to D's last bit (about a 2^24th of D) at any size, where the squares' difference would lose it and a 32-bit square would wrap past a radius of some 2^14 pixels.
fn glow(acc: (U, U), g: U, live: M, x: U, y: U) -> (U, U) {
    use crate::gpu_layout::{glow as e, GLOWS_WORD};
    let w = |k: u32| ssa::load(slot::ITEMS, (g << 4) + U::splat(GLOWS_WORD), 2, 4 * k as i16);
    let one = U::splat(1);
    let xx = F::from_u32((x << 1) + one) - F::from_bits(w(e::CX2));
    let yy = F::from_u32((y << 1) + one) - F::from_bits(w(e::CY2));
    let d = xx.mul_add(xx, yy * yy).sqrt();
    let rad = F::from_bits(w(e::RAD));
    let q4 = (d - rad) * (d + rad);
    let hit = live & q4.gt(F::splat(0.)) & q4.lt(F::from_bits(w(e::REACH)));
    ssa::when(hit, acc, || {
        // The profile: 1 − (log 2 of q − log 2 of q0) over the span, held to 0 to 1.
        // WHY the hold: it is the profile's own shape (full light from the edge to q0, none past the reach: `glow_log`'s `clamp(0, span)`), not a guard; `hit` already ends it at the reach.
        let t = ((q4.log2_hw() - F::from_bits(w(e::L0))) * F::from_bits(w(e::PER_SPAN))).max(F::splat(0.)).min(F::splat(1.));
        let k = F::splat(1.) - t;
        // The light: the colour at α = peak · k (Q15, each lane floored, as a circle's ring is scaled).
        let lit = scale((w(e::COLOUR_LO), w(e::COLOUR_HI)), (k * F::from_bits(w(e::PEAK))).to_u32());
        let acc = under(acc, lit);
        // The multiply behind it: black at α = dark · k (16 bits; `DARK` is at most 65535, so the product is).
        under(acc, (U::splat(0), (k * F::from_bits(w(e::DARK))).to_u32() << 16))
    })
}

/// The kernel, compiled: with the pucks' circles (`items`, the arrow table's walk) or without, and with their fills (`fills`, each worked out at the pixel under its square's ink) or without.
/// Three kernels: the one with fills carries the fill's sum, some sixty float operations, which a deck with no fill on it never needs; a job runs it only when a circle that reaches its rect has a fill (gpu.rs `deck`).
/// Two kernels, not one: the walk keeps its loop's state and the pixel's place live across it, and the kernel with it peaks at about 54 registers (compose-check), past the 32 that leave the GPU its full count of threads a core, where the kernel without it peaks at 22. A job whose rect no circle reaches runs the one without (gpu.rs `deck`), so the deck's frames with no puck on them run as before.
pub fn record(items: bool, fills: bool) -> Compiled {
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
    let (cox, coy) = (ssa::uniform(slot::CANVAS_OFF, 0), ssa::uniform(slot::CANVAS_OFF, 1));
    // The screen's height: the canvas ring's rows.
    let hgt = ssa::uniform(slot::LAYERS, 1);
    // The ring's rows (`RINGB`) are read where they are used, each use its own, so none is held across the walk of a page's orbs in front of it (that walk's `item` is the kernel's peak, and the values held across it found no register).
    let ring_rows = || {
        let rb = ssa::uniform(slot::RINGB, 0);
        (rb & low, rb >> 16)
    };
    let in_ring = || {
        let (ry0, ry1) = ring_rows();
        (layers & U::splat(4)).ne(zero) & y.ge(ry0) & y.lt(ry1)
    };
    // The text layer's rows (`TEXTB`): a warp on a row neither band names reads nothing of it (a row is one y across a warp, so the skip is the warp's).
    // WHY the two compares a band: they guard no memory (every row of the layer lies in the block) and change no pixel (the layer is clear on the rows no band names); they are the frame's cost alone, a whole glass of the deck's overlay being read for three discs at its edges otherwise (docs/PUCK-LAYERS.md "The deck's overlay").
    let rows_of = |b: U| y.ge(b & low) & y.lt(b >> 16);
    let text_here: M = text_on & (rows_of(ssa::uniform(slot::TEXTB, 0)) | rows_of(ssa::uniform(slot::TEXTB, 1)));
    // The docked input windows' rows (`INPUTB`), as the text layer's: a warp on a row outside them reads nothing of that layer. The compares guard no memory (every row of the layer lies in the block); they keep rows the layer was never written on out of the frame.
    let input_here: M = (layers & U::splat(8)).ne(zero) & rows_of(ssa::uniform(slot::INPUTB, 0));
    // A puck's flip writes its circle alone (`dslot::ONLY`): the pixel in the circle's square's doubled coordinates from its centre, as `item` tests it, inside d². A warp wholly outside the circle does nothing.
    // WHY the test: outside the circle a flip changes nothing (the glow, the page and the wallpaper are as the phase holds them), so those pixels are left as they are, not composed again to the same words.
    let here = if items {
        let od = ssa::uniform(slot::ONLY_D, 0);
        let one = U::splat(1);
        let xx = ((x - ssa::uniform(slot::ONLY, 0)) << 1) + one - od;
        let yy = ((y - ssa::uniform(slot::ONLY, 1)) << 1) + one - od;
        x.lt(x1) & (od.eq(zero) | (xx.wrapping_mul(xx) + yy.wrapping_mul(yy)).lt(od.wrapping_mul(od)))
    } else {
        x.lt(x1)
    };
    ssa::when(here, (), || {
        // 0. The front.
        // Measuring (gpu_layout.rs `dslot::LAYERS` bits 5 to 9, display op 86; the Pro, 2026-12-13: a whole glass's job about 7 ms whatever the tiles' side, so the cost is a pixel's own): bit 6 reads no front, every pixel as `PASS`.
        let (flo, fhi) = ssa::when((layers & U::splat(64)).eq(zero), (zero, U::splat(0x7FFF << 17)), || (ssa::load(slot::FRONT, at, 3, 0), ssa::load(slot::FRONT, at, 3, 4)));
        // 1. The scene, front to back from an empty accumulator (AGENT.md "Compositing": opaque stops the walk): the docked input windows, the text, the scrolled page's ring on its rows, the pucks' circles, the canvas, the wallpaper, each read only where what is in front of it still lets something thru (a warp whose pixels are all opaque reads nothing behind), and nothing of it where the front layer covers the pixel whole.
        // The ring: glass row y reads ring row y0 + (y − y0 + o) mod (y1 − y0), o in [0, y1 − y0), so the sum is under twice the band and one subtraction wraps it.
        let t = fhi >> 17;
        let empty = (zero, zero);
        let open = |a: (U, U)| (a.1 >> 16).lt(low);
        // The scene alone (gpu_layout.rs `dslot::LAYERS` bit 4, the capture's job): made at every pixel whatever is in front, and stored as it is, a canvas pixel of two words at `PHASE`, with no front over it and no present.
        let cap: M = (layers & U::splat(16)).ne(zero);
        let p = ssa::when(t.ne(zero) | cap, empty, || {
            let acc = ssa::when(input_here, empty, || (ssa::load(slot::INPUT, at, 3, 0), ssa::load(slot::INPUT, at, 3, 4)));
            // The lifted circle (`dslot::ONLY_D`'s second word: one more than its entry, 0 none), in front of the text layer, so the circle a finger carries passes over the map's drop targets (docs/PUCK-LAYERS.md "The lifted circle"; owner, 2026-12-23: "whatever is currently being moved on the top so that we can show it over the drop targets"). Its entry is in no tile's list (gpu_layout.rs `tile_lists`), so the walk below does not meet it again.
            let acc = if !items {
                acc
            } else {
                let lift = ssa::uniform(slot::ONLY_D, 1);
                ssa::when(lift.ne(zero) & open(acc), acc, || item(acc, lift - U::splat(1), M::splat(true), x, y, ssa::uniform(slot::ITEMN, 1), fills))
            };
            let acc = ssa::when(text_here & open(acc), acc, || under(acc, (ssa::load(slot::TEXT, at, 3, 0), ssa::load(slot::TEXT, at, 3, 4))));
            // The tile's words are read where they are used, each walk its own, so none is held across another.
            let tile = || {
                let side = ssa::uniform(slot::TILES_W, 1);
                let t = y.shr_by(side).wrapping_mul(ssa::uniform(slot::TILES_W, 0)) + x.shr_by(side);
                (ssa::load(slot::TILES, t, 3, 0), ssa::load(slot::TILES, t, 3, 4))
            };
            // A page's orbs (`dslot::FRONTN`; docs/PUCK-LAYERS.md "An orb"): the table's first entries, in front of the ring and on its rows alone, so an orb scrolls with its page and ends where the page's band does. They are the first of each tile's list (the lists keep the table's order), so the walk ends at the first entry that is not one.
            let acc = if !items {
                acc
            } else {
                let nf = ssa::uniform(slot::FRONTN, 0);
                ssa::when(rows_of(ssa::uniform(slot::FRONTN, 1)) & nf.ne(zero) & open(acc), acc, || {
                    let (first, counts) = tile();
                    let n_items = counts & low;
                    ssa::when(n_items.ne(zero), acc, || {
                        let curve = ssa::uniform(slot::ITEMN, 1);
                        let (a0, a1, _) = ssa::iterate(
                            crate::gpu_layout::ITEMS_MAX,
                            (acc.0, acc.1, zero),
                            |_, (a0, a1, k)| {
                                let i = ssa::load16(slot::TILE_LISTS, first + k, 1, 0);
                                let fore = k.lt(n_items) & i.lt(nf);
                                // No orb lies on a fill: the walk without them.
                                let a = item((a0, a1), i, fore, x, y, curve, false);
                                let k1 = k + U::splat(1);
                                ((a.0, a.1, k1), fore & k1.lt(n_items) & open(a))
                            },
                            |_, s| s,
                        );
                        (a0, a1)
                    })
                })
            };
            let acc = ssa::when(in_ring() & open(acc), acc, || {
                let (ry0, ry1) = ring_rows();
                let r = y - ry0 + ssa::uniform(slot::RINGB, 1);
                let hh = ry1 - ry0;
                let row = ry0 + U::select(r.ge(hh), r - hh, r);
                let i = row.wrapping_mul(w) + x;
                under(acc, (ssa::load(slot::RING, i, 3, 0), ssa::load(slot::RING, i, 3, 4)))
            });
            // The pucks' circles (docs/PUCK-LAYERS.md), front to back, by the pixel's tile (gpu_layout.rs `TILE_LOG2`): the tile's list names the circles that reach it, in the arrow table's order (smallest first), each `under` what is in front, the walk ended where the accumulator is opaque (a circle's interior) or at the list's end; none read when the list is empty or the pixel already opaque.
            let acc = if !items {
                acc
            } else {
                let curve = ssa::uniform(slot::ITEMN, 1);
                // Measuring: bit 8 walks no circle.
                ssa::when(open(acc) & (layers & U::splat(256)).eq(zero), acc, || {
                    let (first, counts) = tile();
                    let n_items = counts & low;
                    ssa::when(n_items.ne(zero), acc, || {
                        let (a0, a1, _) = ssa::iterate(
                            crate::gpu_layout::ITEMS_MAX,
                            (acc.0, acc.1, zero),
                            |_, (a0, a1, k)| {
                                let i = ssa::load16(slot::TILE_LISTS, first + k, 1, 0);
                                // A page's orb (the table's first `FRONTN`) is the walk in front of the ring's, never this one's.
                                let a = item((a0, a1), i, k.lt(n_items) & i.ge(ssa::uniform(slot::FRONTN, 0)), x, y, curve, fills);
                                let k1 = k + U::splat(1);
                                ((a.0, a.1, k1), k1.lt(n_items) & open(a))
                            },
                            |_, s| s,
                        );
                        (a0, a1)
                    })
                })
            };
            // The glows, under every circle (`glow`): the tile's glows, after its circles in its list, in the glow table's order, each `under` what is in front, ended where the accumulator is opaque.
            let acc = if !items {
                acc
            } else {
                // Measuring: bit 9 walks no glow.
                ssa::when(open(acc) & (layers & U::splat(512)).eq(zero), acc, || {
                    let (first, counts) = tile();
                    let n_glows = counts >> 16;
                    let first = first + (counts & low);
                    ssa::when(n_glows.ne(zero), acc, || {
                        let (a0, a1, _) = ssa::iterate(
                            crate::gpu_layout::ITEMS_MAX,
                            (acc.0, acc.1, zero),
                            |_, (a0, a1, k)| {
                                let g = ssa::load16(slot::TILE_LISTS, first + k, 1, 0);
                                let a = glow((a0, a1), g, k.lt(n_glows), x, y);
                                let k1 = k + U::splat(1);
                                ((a.0, a.1, k1), k1.lt(n_glows) & open(a))
                            },
                            |_, s| s,
                        );
                        (a0, a1)
                    })
                })
            };
            // The canvas a ring at an offset (6.15): screen (x, y) reads canvas ((x + ox) mod W, (y + oy) mod H), each sum under twice its side, so one subtraction wraps it.
            // Measuring: bit 5 reads no canvas.
            let acc = ssa::when(open(acc) & (layers & U::splat(32)).eq(zero), acc, || {
                let (cx, cy) = (x + cox, y + coy);
                let cx = U::select(cx.ge(w), cx - w, cx);
                let cy = U::select(cy.ge(hgt), cy - hgt, cy);
                let ci = cy.wrapping_mul(w) + cx;
                under(acc, (ssa::load(slot::CANVAS, ci, 3, 0), ssa::load(slot::CANVAS, ci, 3, 4)))
            });
            ssa::when(wall_on & open(acc), acc, || under(acc, (ssa::load(slot::WALL, at, 3, 0), ssa::load(slot::WALL, at, 3, 4))))
        });
        ssa::when(cap, (), || {
            ssa::store_at(slot::PHASE, at, 3, 0, p.0);
            ssa::store_at(slot::PHASE, at, 3, 4, p.1);
        });
        ssa::when(!cap, (), || {
        // 2. Under the front: `PASS` sends the scene out whole (the canvas's fourth lane is its α, not flags: dithered); else each channel the front's plus the scene's by what shows (Q14), the front's no-dither bit.
        let pass = t.eq(U::splat(0x7FFF));
        let ch = |f: U, s: U| U::select(pass, s, f + (s.wrapping_mul(t) >> 14));
        let cr = ch(flo & low, p.0 & low);
        let cg = ch(flo >> 16, p.0 >> 16);
        let cb = ch(fhi & low, p.1 & low);
        let flag = U::select(pass, zero, (fhi >> 16) & U::splat(1));
        // 3. The present, the room's set.
        let pr = Present { light: slot::PLIGHT, code: slot::PCODE, set: Words::Uniform(slot::SET), set_abs: None, blue: slot::BLUE, screen: slot::SCREEN };
        // Measuring: bit 7 stores the red lane with no present (the glass shows nonsense while it is set).
        let word = ssa::when((layers & U::splat(128)).eq(zero), cr, || present(&pr, [cr, cg, cb], flag, M::splat(false), M::splat(false), x, y));
        ssa::store_at(slot::PHASE, at, 2, 0, word);
        });
    });
    ssa::compile()
}
