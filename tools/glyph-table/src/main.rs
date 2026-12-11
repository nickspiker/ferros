//! A face's glyphs as a table of signed distances, for the GPU's sampler to letter from (docs/GPU.md "The glyph tables"; owner, 2026-12-11: "the glyph table will be built by the CPU", "Signed distance from line edge for all fonts", "WE generate them and ship them", and to a cell of 64 texels an em, "then I'm down!").
//!
//! - **One scale a face**: `EM` texels an em, so a distance means the same in every glyph.
//! - **A texel** is the distance from its centre to the glyph's outline, in texels, positive inside: 2^15 on the edge, `SPAN` texels to either end of the 16 bits. The distance is to the outline's own curves (each flattened to `STEPS` chords), not to a bitmap of them.
//! - **Cropped** (owner: "glyph widths/heights for the map, I'd presume we can crop those?"): a glyph takes its own box and `SPAN` texels of margin round it, where the distance runs out; a record a glyph says where its box lies in the page, where the box sits from the pen and how far the pen moves on.
//! - **The page**: the boxes on shelves across `PAGE_W` texels, as many rows as they need. A row is `PAGE_W` texels of 2 bytes, a multiple of 64 bytes, which the Pro's texture unit needs of a plane (docs/GPU.md "The sampler", run 4).
//! - **The file** is one VSF: the table's numbers, the page as a tensor of u16, a section a glyph.
//!
//! `glyph-table <face.ttf> <name> --out <table.vsf>` writes it. `--check <px>` renders a line from the table at that size, read as the Pro's sampler reads (its 8-bit weights), beside the outlines' own coverage, says how far apart they are, and with `--picture <file>` leaves both as raw 8-bit rows to look at.

use swash::scale::ScaleContext;
use swash::FontRef;
use vsf::types::Tensor;
use vsf::vsf_builder::VsfBuilder;
use vsf::{VsfSection, VsfType};

/// Texels an em: 2^6.
const EM: usize = 1 << 6;
/// The distance's reach to either side of the edge, texels: 2^3, an eighth of an em. What a weight, an outline or a glow can move the edge by.
const SPAN: usize = 1 << 3;
/// The page's width, texels: 2^10, a row of 2^11 bytes.
const PAGE_W: usize = 1 << 10;
/// The chords a curve is flattened to: 2^4.
const STEPS: usize = 1 << 4;

fn die(m: impl std::fmt::Display) -> ! {
    eprintln!("glyph-table: {m}");
    std::process::exit(1)
}

/// The characters of a page: printable ASCII, tatau's dozenal digits (G#10 to G#1B in the +glyphs cut), Latin-1's letters and signs, the Māori macrons, and the signs the system's own words use; those the face has, 256 at most.
fn characters() -> Vec<char> {
    let mut v: Vec<char> = (0x20u32..0x7F).chain(0x10..0x1C).chain(0xA1..0x100).filter_map(char::from_u32).collect();
    v.extend("ĀāĒēĪīŌōŪū‘’“”–…•€°×÷←↑→↓≤≥≠≈∞√µΩπ".chars());
    v
}

struct Glyph {
    ch: char,
    /// The box in the page: (x, y, w, h), texels.
    at: (usize, usize, usize, usize),
    /// The box's left edge from the pen and its top edge above the baseline, texels.
    bearing: (i32, i32),
    /// The pen's move, 2^-6 of a texel.
    advance: i32,
    /// The distances, row by row from the top.
    d: Vec<u16>,
}

/// A glyph's outline at `EM` texels an em as chords, y up from the baseline.
fn chords(font: FontRef, ctx: &mut ScaleContext, ch: char, size: f32) -> Vec<[(f32, f32); 2]> {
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
fn distance(segs: &[[(f32, f32); 2]], x: f32, y: f32) -> f32 {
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
fn code(d: f32) -> u16 {
    (32768. + (d / SPAN as f32).clamp(-1., 1.) * 32767.) as u16
}

fn build(font: FontRef) -> (Vec<Glyph>, Vec<u16>, usize) {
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
    if glyphs.len() > 256 {
        die(format!("{} glyphs: a page holds 256", glyphs.len()));
    }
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
fn sample(page: &[u16], rows: usize, u: f32, v: f32) -> f32 {
    let fix = |p: f32| (p * 256.).round_ties_even() as i64 - 128;
    let (fx, fy) = (fix(u), fix(v));
    let (x, y, a, b) = (fx >> 8, fy >> 8, (fx & 255) as u64, (fy & 255) as u64);
    let t = |x: i64, y: i64| page[y.clamp(0, rows as i64 - 1) as usize * PAGE_W + x.clamp(0, PAGE_W as i64 - 1) as usize] as u64;
    let w = (a * b + 128) >> 8;
    let sum = t(x, y) * (256 + w - a - b) + t(x + 1, y) * (a - w) + t(x, y + 1) * (b - w) + t(x + 1, y + 1) * w;
    sum as f32 / 256.
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut pos, mut out, mut check, mut picture, mut words) = (Vec::new(), None, None, None, String::from("Hamburgefonstiv 0123456789 @#&"));
    let mut i = 0;
    while i < a.len() {
        let v = || a.get(i + 1).cloned().unwrap_or_else(|| die(format!("{} wants a value", a[i])));
        match a[i].as_str() {
            "--out" => (out, i) = (Some(v()), i + 1),
            "--check" => (check, i) = (Some(v().parse::<f32>().unwrap_or_else(|e| die(e))), i + 1),
            "--picture" => (picture, i) = (Some(v()), i + 1),
            "--words" => (words, i) = (v(), i + 1),
            _ => pos.push(a[i].clone()),
        }
        i += 1;
    }
    let [ttf, name] = pos.as_slice() else { die("usage: glyph-table <face.ttf> <name> [--out <table.vsf>] [--check <px> [--words <text>] [--picture <file>]]") };
    let bytes = std::fs::read(ttf).unwrap_or_else(|e| die(format!("{ttf}: {e}")));
    let font = FontRef::from_index(&bytes, 0).unwrap_or_else(|| die("not a face"));
    let (glyphs, page, rows) = build(font);
    let inked: usize = glyphs.iter().map(|g| g.at.2 * g.at.3).sum();
    println!("{name}: {} glyphs at {EM} texels an em, the distance to {SPAN} texels; the page {PAGE_W} by {rows} texels, {} KiB, {} of 256 parts of it in boxes", glyphs.len(), PAGE_W * rows * 2 >> 10, inked * 256 / (PAGE_W * rows));

    if let Some(out) = out {
        let m = font.metrics(&[]).scale(EM as f32);
        let mut t = VsfSection::new("glyph_table");
        t.add_field("face", VsfType::a(vsf::Ascii::checked("face", name.clone())));
        t.add_field("em", VsfType::u(EM, false));
        t.add_field("span", VsfType::u(SPAN, false));
        t.add_field_multi("line", vec![VsfType::i((m.ascent * 64.).round() as isize), VsfType::i((m.descent * 64.).round() as isize)]);
        t.add_field("page", VsfType::t_u4(Tensor { shape: vec![rows, PAGE_W], data: page.clone() }));
        let mut b = VsfBuilder::new().provenance_only().add_section_direct(t);
        for g in &glyphs {
            let mut s = VsfSection::new("glyph");
            s.add_field("char", VsfType::u(g.ch as usize, false));
            s.add_field_multi("box", [g.at.0, g.at.1, g.at.2, g.at.3].iter().map(|&v| VsfType::u(v, false)).collect());
            s.add_field_multi("bearing", vec![VsfType::i(g.bearing.0 as isize), VsfType::i(g.bearing.1 as isize)]);
            s.add_field("advance", VsfType::i(g.advance as isize));
            b = b.add_section_direct(s);
        }
        let file = b.build().unwrap_or_else(|e| die(e));
        std::fs::write(&out, &file).unwrap_or_else(|e| die(format!("{out}: {e}")));
        println!("{out}: {} bytes", file.len());
    }

    if let Some(px) = check {
        // The line from the table: each pixel's centre into the glyph's box, the distance in pixels, a pixel's ramp across the edge.
        // WHY the bounds on the loops and the coverage: a glyph's box is cut to the picture, and a ramp a pixel wide across the edge is the coverage, whole inside and nothing outside.
        let scale = px / EM as f32;
        let width: f32 = words.chars().filter_map(|c| glyphs.iter().find(|g| g.ch == c)).map(|g| g.advance as f32 / 64. * scale).sum();
        let (w, h) = (width.ceil() as usize + 2 * px as usize / 4, (px * 1.5).ceil() as usize);
        let base = px * 1.1;
        let mut table = vec![0f32; w * h];
        let mut pen = px / 4.;
        for c in words.chars() {
            let Some(g) = glyphs.iter().find(|g| g.ch == c) else { continue };
            let (gx, gy, gw, gh) = g.at;
            let (left, top) = (pen + g.bearing.0 as f32 * scale, base - g.bearing.1 as f32 * scale);
            for y in (top.floor().max(0.) as usize)..((top + gh as f32 * scale).ceil() as usize).min(h) {
                for x in (left.floor().max(0.) as usize)..((left + gw as f32 * scale).ceil() as usize).min(w) {
                    let (u, v) = ((x as f32 + 0.5 - left) / scale, (y as f32 + 0.5 - top) / scale);
                    if u < 0.5 || v < 0.5 || u > gw as f32 - 0.5 || v > gh as f32 - 0.5 {
                        continue;
                    }
                    let d = (sample(&page, rows, gx as f32 + u, gy as f32 + v) - 32768.) / 32767. * SPAN as f32 * scale;
                    let cov = (d + 0.5).clamp(0., 1.);
                    table[y * w + x] = table[y * w + x].max(cov);
                }
            }
            pen += g.advance as f32 / 64. * scale;
        }
        // The same line from the outlines: 2^4 by 2^4 points a pixel inside or not.
        let mut ctx = ScaleContext::new();
        let mut truth = vec![0f32; w * h];
        let mut pen = px / 4.;
        const N: usize = 1 << 4;
        for c in words.chars() {
            let Some(g) = glyphs.iter().find(|g| g.ch == c) else { continue };
            let segs = chords(font, &mut ctx, c, px);
            if !segs.is_empty() {
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for s in &segs {
                    for p in s {
                        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
                    }
                }
                for y in ((base - y1).floor().max(0.) as usize)..((base - y0).ceil() as usize + 1).min(h) {
                    for x in ((pen + x0).floor().max(0.) as usize)..((pen + x1).ceil() as usize + 1).min(w) {
                        let mut n = 0;
                        for j in 0..N {
                            for i in 0..N {
                                let (fx, fy) = (x as f32 + (i as f32 + 0.5) / N as f32 - pen, base - (y as f32 + (j as f32 + 0.5) / N as f32));
                                n += (distance(&segs, fx, fy) > 0.) as usize;
                            }
                        }
                        truth[y * w + x] = truth[y * w + x].max(n as f32 / (N * N) as f32);
                    }
                }
            }
            pen += g.advance as f32 / 64. * scale;
        }
        let (mut worst, mut sum, mut over) = (0f32, 0f64, 0usize);
        for (a, b) in table.iter().zip(&truth) {
            let e = (a - b).abs();
            worst = worst.max(e);
            sum += e as f64;
            over += (e > 0.25) as usize;
        }
        println!("{name} at {px} px, {w} by {h}: the table's coverage from the outlines' own: the most {:.3}, the mean {:.4} of a pixel's whole, {over} pixels past a quarter", worst, sum / (w * h) as f64);
        if let Some(p) = picture {
            let mut raw = Vec::with_capacity(2 * w * h);
            for img in [&table, &truth] {
                raw.extend(img.iter().map(|&c| (c * 255. + 0.5) as u8));
            }
            std::fs::write(&p, raw).unwrap_or_else(|e| die(format!("{p}: {e}")));
            println!("{p}: {w} by {} bytes, the table's line above the outlines'", 2 * h);
        }
    }
}
