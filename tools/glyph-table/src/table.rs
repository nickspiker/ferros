//! A face's glyphs as a page of signed distances and a record a glyph (tools/glyph-table's doc; docs/GPU.md "The glyph tables"): what the generator writes and what a check of a lettering kernel reads (tools/compose-check takes this file by its path).

use swash::scale::ScaleContext;
use swash::FontRef;

/// Texels an em: 2^6.
pub const EM: usize = 1 << 6;
/// The distance's reach to either side of the edge, texels: 2^3, an eighth of an em. What a weight, an outline or a glow can move the edge by.
pub const SPAN: usize = 1 << 3;
/// The page's width, texels: 2^10, a row of 2^11 bytes.
pub const PAGE_W: usize = 1 << 10;
/// The chords a curve is flattened to: 2^4.
const STEPS: usize = 1 << 4;

/// The characters of a page: printable ASCII, tatau's dozenal digits (G#10 to G#1B in the +glyphs cut), Latin-1's letters and signs, the Māori macrons, and the signs the system's own words use; those the face has, 256 at most.
pub fn characters() -> Vec<char> {
    let mut v: Vec<char> = (0x20u32..0x7F).chain(0x10..0x1C).chain(0xA1..0x100).filter_map(char::from_u32).collect();
    v.extend("ĀāĒēĪīŌōŪū‘’“”–…•€°×÷←↑→↓≤≥≠≈∞√µΩπ".chars());
    // The keyboard's pages of symbols past those (crates/honeycomb `PAGES`): every character the keys can show has its glyph here, where the face has one.
    v.extend("₽‹›™†‡∆∑∏∫∂‰".chars());
    v
}

pub struct Glyph {
    pub ch: char,
    /// The box in the page: (x, y, w, h), texels.
    pub at: (usize, usize, usize, usize),
    /// The box's left edge from the pen and its top edge above the baseline, texels.
    pub bearing: (i32, i32),
    /// The pen's move, 2^-6 of a texel.
    pub advance: i32,
    /// The distances, row by row from the top.
    pub d: Vec<u16>,
}

/// A glyph's outline at `EM` texels an em as chords, y up from the baseline.
pub fn chords(font: FontRef, ctx: &mut ScaleContext, ch: char, size: f32) -> Vec<[(f32, f32); 2]> {
    let mut scaler = ctx.builder(font).size(size).hint(false).build();
    let Some(o) = scaler.scale_outline(font.charmap().map(ch)) else { return Vec::new() };
    let (mut out, mut start, mut at) = (Vec::new(), (0f32, 0f32), (0f32, 0f32));
    let curve = |out: &mut Vec<[(f32, f32); 2]>, from: (f32, f32), f: &dyn Fn(f32) -> (f32, f32)| {
        let mut a = from;
        for k in 1..=STEPS {
            let b = f(k as f32 / STEPS as f32);
            out.push([a, b]);
            a = b;
        }
        a
    };
    // The outline as swash holds it: its points, and a verb a piece saying how many of them it takes. The verbs by their order in the path crate swash is built on (move 0, line 1, cubic 2, quadratic 3, close 4), since that crate's name is not written here.
    let pts = o.points();
    let mut n = 0;
    let mut next = || {
        let p = (pts[n].x, pts[n].y);
        n += 1;
        p
    };
    for v in o.verbs() {
        match *v as u8 {
            0 => {
                start = next();
                at = start;
            }
            1 => {
                let p = next();
                out.push([at, p]);
                at = p;
            }
            3 => {
                let (a, c, p) = (at, next(), next());
                at = curve(&mut out, a, &|t| {
                    let u = 1. - t;
                    (u * u * a.0 + 2. * u * t * c.0 + t * t * p.0, u * u * a.1 + 2. * u * t * c.1 + t * t * p.1)
                });
            }
            2 => {
                let (a, c0, c1, p) = (at, next(), next(), next());
                at = curve(&mut out, a, &|t| {
                    let u = 1. - t;
                    let w = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
                    (w[0] * a.0 + w[1] * c0.0 + w[2] * c1.0 + w[3] * p.0, w[0] * a.1 + w[1] * c0.1 + w[2] * c1.1 + w[3] * p.1)
                });
            }
            _ => {
                if at != start {
                    out.push([at, start]);
                }
                at = start;
            }
        }
    }
    out
}

/// The signed distance from (x, y) to the outline, positive inside (the nonzero winding rule, as the rasteriser fills).
pub fn distance(segs: &[[(f32, f32); 2]], x: f32, y: f32) -> f32 {
    let (mut best, mut wind) = (f32::MAX, 0i32);
    for &[a, b] in segs {
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let (px, py) = (x - a.0, y - a.1);
        let len2 = ex * ex + ey * ey;
        // A chord of no length is its point. WHY the clamp: the nearest point of a chord is the foot of the perpendicular held to the chord's two ends; it is the distance's own definition, not a guard.
        let t = if len2 > 0. { ((px * ex + py * ey) / len2).clamp(0., 1.) } else { 0. };
        let (dx, dy) = (px - t * ex, py - t * ey);
        best = best.min(dx * dx + dy * dy);
        // The winding: the chords that cross the ray to the right of the point, up or down.
        if (a.1 <= y) != (b.1 <= y) {
            let cross = ex * py - ey * px;
            if (b.1 > a.1) == (cross > 0.) {
                wind += if b.1 > a.1 { 1 } else { -1 };
            }
        }
    }
    let d = best.sqrt();
    if wind != 0 { d } else { -d }
}

/// A distance in texels as the table's 16 bits: 2^15 on the edge, `SPAN` texels to either end. The ends hold: past the span the table says the span, which is the encoding's range and what the margin is sized to.
pub fn code(d: f32) -> u16 {
    (32768. + (d / SPAN as f32).clamp(-1., 1.) * 32767.) as u16
}

pub fn build(font: FontRef) -> (Vec<Glyph>, Vec<u16>, usize) {
    let mut ctx = ScaleContext::new();
    let cm = font.charmap();
    let gm = font.glyph_metrics(&[]).scale(EM as f32);
    let mut glyphs = Vec::new();
    for ch in characters() {
        let gid = cm.map(ch);
        if gid == 0 {
            continue;
        }
        let segs = chords(font, &mut ctx, ch, EM as f32);
        let advance = (gm.advance_width(gid) * 64.).round() as i32;
        if segs.is_empty() {
            glyphs.push(Glyph { ch, at: (0, 0, 0, 0), bearing: (0, 0), advance, d: Vec::new() });
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for s in &segs {
            for p in s {
                (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
            }
        }
        let m = SPAN as i32;
        let (l, b, r, t) = (x0.floor() as i32 - m, y0.floor() as i32 - m, x1.ceil() as i32 + m, y1.ceil() as i32 + m);
        let (w, h) = ((r - l) as usize, (t - b) as usize);
        let mut d = vec![0u16; w * h];
        for j in 0..h {
            for i in 0..w {
                d[j * w + i] = code(distance(&segs, l as f32 + i as f32 + 0.5, t as f32 - j as f32 - 0.5));
            }
        }
        glyphs.push(Glyph { ch, at: (0, 0, w, h), bearing: (l, t), advance, d });
    }
    assert!(glyphs.len() <= 256, "{} glyphs: a page holds 256", glyphs.len());
    // The shelves: the tallest first, each shelf as tall as its first box.
    let mut order: Vec<usize> = (0..glyphs.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(glyphs[i].at.3));
    let (mut x, mut y, mut shelf) = (0usize, 0usize, 0usize);
    for &i in &order {
        let (w, h) = (glyphs[i].at.2, glyphs[i].at.3);
        if x + w > PAGE_W {
            (x, y, shelf) = (0, y + shelf, 0);
        }
        glyphs[i].at = (x, y, w, h);
        x += w;
        shelf = shelf.max(h);
    }
    let rows = y + shelf;
    // Outside every box the page says the far outside.
    let mut page = vec![code(-(SPAN as f32)); PAGE_W * rows];
    for g in &glyphs {
        let (gx, gy, w, h) = g.at;
        for j in 0..h {
            page[(gy + j) * PAGE_W + gx..(gy + j) * PAGE_W + gx + w].copy_from_slice(&g.d[j * w..(j + 1) * w]);
        }
    }
    (glyphs, page, rows)
}

/// The page at (u, v) texels as the Pro's sampler reads it (valhall::tex `linear`): the place to 2^-8 of a texel, the far texel's weight the fractions' product rounded to 8 bits, the other three kept to each fraction's sum; the edge's texel past the page.
pub fn sample(page: &[u16], rows: usize, u: f32, v: f32) -> f32 {
    let fix = |p: f32| (p * 256.).round_ties_even() as i64 - 128;
    let (fx, fy) = (fix(u), fix(v));
    let (x, y, a, b) = (fx >> 8, fy >> 8, (fx & 255) as u64, (fy & 255) as u64);
    let t = |x: i64, y: i64| page[y.clamp(0, rows as i64 - 1) as usize * PAGE_W + x.clamp(0, PAGE_W as i64 - 1) as usize] as u64;
    let w = (a * b + 128) >> 8;
    let sum = t(x, y) * (256 + w - a - b) + t(x + 1, y) * (a - w) + t(x, y + 1) * (b - w) + t(x + 1, y + 1) * w;
    sum as f32 / 256.
}


/// The page as it ships (owner, 2026-12-11: "if we ship and do the diff from previous px for our maps, the ROM should compress that itself well, then we just put the uncompressed cropped glyphs on disk during install"): each texel less the one before it in reading order, the first less 0.
/// WHY the wrapping subtract: the difference is taken modulo 2^16 so that `whole`'s wrapping sum gives every texel back exactly; a distance field steps a little from texel to texel, so most differences are small numbers either side of 0.
pub fn differences(page: &[u16]) -> Vec<u16> {
    let mut before = 0u16;
    page.iter().map(|&t| t.wrapping_sub(core::mem::replace(&mut before, t))).collect()
}

/// The page back from its differences: the running sum modulo 2^16, what an install does once before the page goes to disk.
pub fn whole(differences: &[u16]) -> Vec<u16> {
    let mut t = 0u16;
    differences
        .iter()
        .map(|&d| {
            t = t.wrapping_add(d);
            t
        })
        .collect()
}
