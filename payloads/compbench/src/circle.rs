//! Mode 25: one puck's circle composed into a phase, the open questions of docs/PUCK-LAYERS.md measured on the device before the display's kernel is written (owner, 2026-12-09).
//! Shared by the device bench (main.rs `circle_bench`), the kernels' recording (kernel.rs `record_circle`, run by build.rs on the host) and the host check (tools/compbench-check).
//!
//! The scene: a circle d = 600 pixels across whose square sits at a whole-pixel corner (x0, y0) of the Pro's glass, its centre the square's centre.
//! Each pixel of the square, front to back: the front layer, the item (its buffer pixel under the circle's plane colour, so opaque), and where the edge leaves room, the glow (held at its value at the edge), the page and the wallpaper.
//! The test in integers (doubled coordinates, so a half-pixel centre is exact for odd and even d): X = 2i + 1 − d, Y = 2j + 1 − d, q4 = X² + Y²; the interior q4 ≤ (d − 2)², the ring (d − 2)² < q4 < d² (from r − 1 to r, inside the square), outside q4 ≥ d² (not written).
//! The ring's coverage: t = (d² − q4) / (4d − 4) in Q15 by a reciprocal multiply and a shift (both floors), fluor's linear ramp in the squared distance; or its smoothstep t²(3 − 2t) in Q15, C¹ at both joins, by a uniform (`cs::CURVE`, the owner's toggle); every lane of the item scaled by it, floored.
//! The variants, each a kernel (kernel.rs `record_circle`):
//! - A `BOX`: the square's d × d launched, a fixed stride, one buffer pixel a glass pixel, the reads behind skipped by a warp whose pixels are all opaque;
//! - B `SPANS`: the same launch, the item stored packed by rows (only the pixels inside), each lane reading its row's span first;
//! - C `BLOCKS`: a square, launched by a table of the 16-pixel blocks that touch the circle;
//! - D `RESAMPLE`: A with the interior sampled bilinear thru a turn and scale (the design's case while a circle is resized or in flight), in Q16 fixed point;
//! - E `EVERY_LANE`: A with every lane reading behind, branchless, against A's skip of an opaque warp.
//! A, B, C, E and D at the identity write the same words; the device checks that, the host checks them against this file's CPU reference (`composite`).

use crate::layout::{BAKED_AT, CANVAS_AT, H, OUT_AT, PANE_AT, PHASES_AT, W};

/// The circle across, and its square's corner on the glass (the centre at (672, 1496), the glass's middle).
pub const D: u32 = 600;
pub const X0: u32 = (W as u32 - D) / 2;
pub const Y0: u32 = (H as u32 - D) / 2;
/// 16-pixel blocks a row of the square (the last one partly past it).
pub const BLOCKS: u32 = D.div_ceil(16);

/// The variants, in kernel order.
pub const BOX: usize = 0;
pub const SPANS: usize = 1;
pub const BLOCKS_TABLE: usize = 2;
pub const RESAMPLE: usize = 3;
pub const EVERY_LANE: usize = 4;
pub const VARIANTS: usize = 5;
pub const NAMES: [&str; VARIANTS] = ["A box, skip behind an opaque warp", "B spans stored", "C block table", "D resampled", "E every lane reads behind"];

/// Where each buffer lies in the block for this mode (the other modes' buffers, reused: mode 25 runs alone).
/// The square, a row and a pixel of nothing before it and two rows after: the resample reads a pixel either side of the square's edge (a rim pixel's neighbours), which land there.
pub const SQUARE_AT: usize = PANE_AT + (1 << 20);
const SQUARE_ROOM: usize = 4 << 20;
/// The pixels of nothing before and after the square.
pub const MARGIN: u32 = D + 1;
pub const PACKED_AT: usize = SQUARE_AT + SQUARE_ROOM;
/// Two words a row of the square: the row's first packed pixel and its first column inside.
pub const SPANS_AT: usize = PACKED_AT + SQUARE_ROOM;
/// A word a block: row << 16 | block.
pub const TABLE_AT: usize = SPANS_AT + (1 << 20);
pub const FRONT_AT: usize = OUT_AT;
pub const PAGE_AT: usize = CANVAS_AT;
pub const WALL_AT: usize = BAKED_AT;
/// The phase written (phase 0), and the device's copy of variant A's words for the others to be checked against (`circle_bench`).
pub const PHASE_AT: usize = PHASES_AT;
pub const KEEP_AT: usize = crate::layout::SHARED_AT;

const _: () = assert!(MARGIN as usize * 8 <= 1 << 20 && (D as usize + 2) * D as usize * 8 <= SQUARE_ROOM && TABLE_AT + 4 * (D * BLOCKS) as usize <= OUT_AT && (D * D * 4) as usize <= 1 << crate::layout::SHARED_ROOM_LOG2);

/// The kernels' uniform slots (the present's are the layout's: `slot::LIGHT`, `CODE`, `BLUE`, `PHASE`, `ODT`, `FRAME`).
pub mod cs {
    pub const ITEM: u8 = 0;
    pub const PAGE: u8 = 1;
    pub const FRONT: u8 = 2;
    pub const WALL: u8 = 3;
    pub const TABLE: u8 = 8;
    /// [x0][y0]
    pub const CORNER: u8 = 9;
    /// [d][blocks a row]
    pub const SIZE: u8 = 10;
    /// [d²][(d − 2)²]
    pub const RADII: u8 = 11;
    /// [⌊2^32 / (4d − 4)⌋][1 / blocks, f32 bits]
    pub const RECIP: u8 = 12;
    /// The circle's plane colour and the glow's at the edge, G2t16.
    pub const PLANE: u8 = 13;
    pub const GLOW: u8 = 14;
    /// The resample's step, Q16 (two's complement): u += cu a column, v += cv a row, and the cross terms.
    pub const STEP: u8 = 15;
    /// [u at (0, 0)][v at (0, 0)], Q16, two's complement.
    pub const ORIGIN: u8 = 16;
    /// [the edge's curve: 0 fluor's linear ramp, 1 the smoothstep]: the owner's toggle (2026-12-09, "Needs a toggle. I need to see the two"), a uniform, not two kernels.
    pub const CURVE: u8 = 17;
}

/// The circle's plane colour (opaque) and the glow's at the edge (half covered), G2t16 as the layout writes it.
pub const PLANE: u64 = 0xFFFF_3000_2800_2000;
pub const GLOW: u64 = 0x8000_0800_2000_6000;

/// The item's buffer pixel (i, j) of the square: a face with see-through parts (so the plane under it shows), its own edge colours to the square's side.
pub fn item_px(i: u32, j: u32) -> u64 {
    let (i, j) = (i as u64, j as u64);
    let a: u64 = if (i >> 5 ^ j >> 5) & 3 == 0 { 0x8000 } else { 0xFFFF };
    let d = |k: u64| ((i * (17 + k) + j * (5 + 3 * k)) & 0x7FFF).min(a);
    a << 48 | d(0) << 32 | d(1) << 16 | d(2)
}

/// The front layer: nothing over the circle but a band of the bars' kind across its top rows.
pub fn front_px(x: u32, y: u32) -> u64 {
    if y >= Y0 && y < Y0 + 24 && (x & 63) < 40 { 0xFFFF_1000_1000_1000 } else { 0 }
}

/// The page: see-through cards (the wallpaper shows between).
pub fn page_px(x: u32, y: u32) -> u64 {
    if (x >> 6 ^ y >> 6) & 1 == 0 {
        return 0;
    }
    let a = 0xC000u64;
    a << 48 | ((x * 7 + y) as u64 & 0x3FFF) << 32 | ((x + y * 3) as u64 & 0x3FFF) << 16 | ((x ^ y) as u64 & 0x3FFF)
}

/// The wallpaper: opaque.
pub fn wall_px(x: u32, y: u32) -> u64 {
    0xFFFF << 48 | ((x * 3) as u64 & 0xFFFF) << 32 | ((y * 5) as u64 & 0xFFFF) << 16 | ((x + y) as u64 & 0xFFFF)
}

/// Square pixel (i, j)'s q4 (its centre's doubled distance from the circle's, squared), exact: |X|, |Y| < d + 2^5.
pub fn q4(i: u32, j: u32) -> u32 {
    let (x, y) = (2 * i as i64 + 1 - D as i64, 2 * j as i64 + 1 - D as i64);
    (x * x + y * y) as u32
}

pub fn inside(i: u32, j: u32) -> bool {
    i < D && q4(i, j) < D * D
}

/// Row j's span: its first column inside and how many (a row of a circle is one run).
pub fn span(j: u32) -> (u32, u32) {
    let first = (0..D).find(|&i| inside(i, j)).unwrap_or(D);
    let n = (first..D).take_while(|&i| inside(i, j)).count() as u32;
    (first, n)
}

/// The edge's reciprocal: ⌊2^32 / (4d − 4)⌋, so (d² − q4) times it is under 2^32 across the ring.
pub const RECIP: u32 = ((1u64 << 32) / (4 * D as u64 - 4)) as u32;

/// The coverage in Q15 at q4: 2^15 in the interior; in the ring fluor's linear ramp t, or its smoothstep t²(3 − 2t) when `smooth`, floored at each step (the kernel's arithmetic, `record_circle`).
pub fn coverage(q4: u32, smooth: bool) -> u32 {
    let inner = (D - 2) * (D - 2);
    if q4 <= inner {
        return 1 << 15;
    }
    let t = (D * D - q4).wrapping_mul(RECIP) >> 17;
    if smooth { ((t * t) >> 15) * (3 * (1 << 15) - 2 * t) >> 15 } else { t }
}

/// fluor's `under` (pixel.rs, Normal, 16 bits) exactly as kernel.rs `under` does it on 32-bit halves (hi = α << 16 | R, lo = G << 16 | B): the top kept where it is opaque.
pub fn under(t: u64, b: u64) -> u64 {
    let (thi, tlo, bhi, blo) = ((t >> 32) as u32, t as u32, (b >> 32) as u32, b as u32);
    let ta = thi >> 16;
    if ta == 0xFFFF {
        return t;
    }
    let f = 0xFFFFu32;
    let consumed = (0x1_0000 - ta).wrapping_mul(bhi >> 16) >> 16;
    let r = (thi & f) + ((bhi & f).wrapping_mul(consumed) >> 16);
    let g = (tlo >> 16) + ((blo >> 16).wrapping_mul(consumed) >> 16);
    let bl = (tlo & f) + ((blo & f).wrapping_mul(consumed) >> 16);
    let a = ta + consumed;
    (((a << 16) | r) as u64) << 32 | ((g << 16) | bl) as u64
}

/// Every lane of `p` times `c` (Q15), floored.
pub fn scale(p: u64, c: u32) -> u64 {
    (0..4).fold(0, |v, k| v | (((p >> (16 * k) & 0xFFFF) * c as u64) >> 15) << (16 * k))
}

/// The resample's transform (Q16, two's complement): buffer u = u0 + i·cu − j·su, v = v0 + i·su + j·cu, each a pixel past the square's own (so a rim pixel's neighbour at −1 is u's 0, never a negative that wraps); the kernel reads from a base `MARGIN` pixels before the square to match.
#[derive(Clone, Copy)]
pub struct Xform {
    pub cu: i32,
    pub su: i32,
    pub u0: i32,
    pub v0: i32,
}

/// The identity: one buffer pixel a glass pixel (the weights then 256, 0, 0, 0).
pub const IDENTITY: Xform = Xform { cu: 1 << 16, su: 0, u0: 1 << 16, v0: 1 << 16 };

/// A turn of about a degree and a half at a scale a hair under one, about the square's centre (299.5 in pixel indices), for the resample's timing (its cost does not depend on the weights). A pixel inside the circle maps to within half a pixel past the square's side, so its four neighbours lie in the square or the margins.
pub const TURNED: Xform = Xform { cu: 65500, su: 1714, u0: 524_125 + (1 << 16), v0: -502_561 + (1 << 16) };

/// Bilinear between four G2t16 pixels, each lane by its own weights in 256ths (sum 256), floored.
pub fn bilerp(p: [u64; 4], fu: u32, fv: u32) -> u64 {
    let w = [(256 - fu) * (256 - fv), fu * (256 - fv), (256 - fu) * fv, fu * fv].map(|x| x as u64 >> 8);
    (0..4).fold(0, |v, k| {
        let s: u64 = (0..4).map(|n| (p[n] >> (16 * k) & 0xFFFF) * w[n]).sum();
        v | (s >> 8) << (16 * k)
    })
}

/// The item's pixel at square (i, j) thru `x` (None: the one to one map), from the buffer as the kernel reads it (`flat`: pixel n at row n / d, column n mod d).
pub fn item_at(i: u32, j: u32, x: Option<Xform>) -> u64 {
    match x {
        None => flat(j * D + i),
        Some(x) => {
            let u = (x.u0 as u32).wrapping_add(i.wrapping_mul(x.cu as u32)).wrapping_sub(j.wrapping_mul(x.su as u32));
            let v = (x.v0 as u32).wrapping_add(i.wrapping_mul(x.su as u32)).wrapping_add(j.wrapping_mul(x.cu as u32));
            let (fu, fv) = (u >> 8 & 255, v >> 8 & 255);
            let n = ((v >> 16) * D + (u >> 16)) as i64 - MARGIN as i64;
            let at = |k: i64| if k < 0 { 0 } else { flat(k as u32) };
            bilerp([at(n), at(n + 1), at(n + D as i64), at(n + D as i64 + 1)], fu, fv)
        }
    }
}

/// The square's buffer as the bench lays it out: pixel n of the face, a row of nothing past it (the resample's neighbours).
pub fn flat(n: u32) -> u64 {
    if n < D * D { item_px(n % D, n / D) } else { 0 }
}

/// Glass pixel (x0 + i, y0 + j)'s composite, front to back (the kernel's order), or None outside the circle (not written).
pub fn composite(i: u32, j: u32, x: Option<Xform>, smooth: bool) -> Option<u64> {
    if !inside(i, j) {
        return None;
    }
    let (gx, gy) = (X0 + i, Y0 + j);
    let edge = scale(under(item_at(i, j, x), PLANE), coverage(q4(i, j), smooth));
    let mut acc = under(front_px(gx, gy), edge);
    for b in [GLOW, page_px(gx, gy), wall_px(gx, gy)] {
        acc = under(acc, b);
    }
    Some(acc)
}

/// The uniforms of variant `v` (`va` the block's GPU address, `x` the resample's transform, `smooth` the edge's curve, `turn` the phase's turn of the thresholds), the present's included, then the kernel's constants. → how many.
pub fn uniforms(u: &mut [u64; 64], v: usize, va: u64, x: Xform, smooth: bool, odt: &[f32; 9], turn: u32, consts: &[u64]) -> usize {
    use crate::layout::slot;
    let pair = |a: u32, b: u32| a as u64 | (b as u64) << 32;
    u[cs::ITEM as usize] = va + match v {
        SPANS => PACKED_AT,
        RESAMPLE => SQUARE_AT - 8 * MARGIN as usize,
        _ => SQUARE_AT,
    } as u64;
    u[cs::PAGE as usize] = va + PAGE_AT as u64;
    u[cs::FRONT as usize] = va + FRONT_AT as u64;
    u[cs::WALL as usize] = va + WALL_AT as u64;
    u[cs::TABLE as usize] = va + if v == SPANS { SPANS_AT } else { TABLE_AT } as u64;
    u[cs::CORNER as usize] = pair(X0, Y0);
    u[cs::SIZE as usize] = pair(D, BLOCKS);
    u[cs::RADII as usize] = pair(D * D, (D - 2) * (D - 2));
    u[cs::RECIP as usize] = pair(RECIP, (1. / BLOCKS as f32).to_bits());
    u[cs::PLANE as usize] = PLANE;
    u[cs::GLOW as usize] = GLOW;
    u[cs::STEP as usize] = pair(x.cu as u32, x.su as u32);
    u[cs::ORIGIN as usize] = pair(x.u0 as u32, x.v0 as u32);
    u[cs::CURVE as usize] = smooth as u64;
    u[slot::LIGHT as usize] = va + crate::layout::LIGHT_AT as u64;
    u[slot::CODE as usize] = va + crate::layout::CODE_AT as u64;
    u[slot::BLUE as usize] = va + crate::layout::BLUE_AT as u64;
    u[slot::PHASE as usize] = va + PHASE_AT as u64;
    for k in 0..5 {
        let w = |j: usize| if j < 9 { odt[j].to_bits() } else { 0 };
        u[slot::ODT as usize + k] = pair(w(2 * k), w(2 * k + 1));
    }
    u[slot::FRAME as usize] = pair(0, turn);
    let n = slot::RESERVED as usize;
    u[n..n + consts.len()].copy_from_slice(consts);
    n + consts.len()
}

/// Variant `v`'s workgroups (16 invocations each), given the block table's length.
pub fn groups(v: usize, table: u32) -> u32 {
    if v == BLOCKS_TABLE { table } else { D * BLOCKS }
}

/// The block table: each 16-pixel block of a square row that holds a pixel inside, row << 16 | block. → into `out`, how many.
pub fn block_table(mut out: impl FnMut(usize, u32)) -> u32 {
    let mut n = 0;
    for j in 0..D {
        let (first, len) = span(j);
        if len == 0 {
            continue;
        }
        for b in first / 16..(first + len).div_ceil(16) {
            out(n as usize, j << 16 | b);
            n += 1;
        }
    }
    n
}

/// The packed item and its spans: row j's pixels inside, one after another; its span words (first packed pixel, first column). → how many pixels.
pub fn pack(mut px: impl FnMut(usize, u64), mut sp: impl FnMut(usize, u32, u32)) -> u32 {
    let mut n = 0;
    for j in 0..D {
        let (first, len) = span(j);
        sp(j as usize, n, first);
        for i in first..first + len {
            px((n + i - first) as usize, item_px(i, j));
        }
        n += len;
    }
    n
}
