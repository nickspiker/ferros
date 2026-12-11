//! A face's glyphs as a table of signed distances, for the GPU's sampler to letter from (docs/GPU.md "The glyph tables"; owner, 2026-12-11: "the glyph table will be built by the CPU", "Signed distance from line edge for all fonts", "WE generate them and ship them", and to a cell of 64 texels an em, "then I'm down!").
//!
//! - **One scale a face**: `EM` texels an em, so a distance means the same in every glyph.
//! - **A texel** is the distance from its centre to the glyph's outline, in texels, positive inside: 2^15 on the edge, `SPAN` texels to either end of the 16 bits. The distance is to the outline's own curves (each flattened to `STEPS` chords), not to a bitmap of them.
//! - **Cropped** (owner: "glyph widths/heights for the map, I'd presume we can crop those?"): a glyph takes its own box and `SPAN` texels of margin round it, where the distance runs out; a record a glyph says where its box lies in the page, where the box sits from the pen and how far the pen moves on.
//! - **The page**: the boxes on shelves across `PAGE_W` texels, as many rows as they need. A row is `PAGE_W` texels of 2 bytes, a multiple of 64 bytes, which the Pro's texture unit needs of a plane (docs/GPU.md "The sampler", run 4).
//! - **The file** is one VSF: the table's numbers, the page as a tensor of u16, a section a glyph.
//!
//! `glyph-table <face.ttf> <name> --out <table.vsf>` writes it as it ships, the page as each texel's difference from the one before (owner: "if we ship and do the diff from previous px for our maps, the ROM should compress that itself well"); `--raw` writes the page itself, as it lies on a device after an install. `--check <px>` renders a line from the table at that size, read as the Pro's sampler reads (its 8-bit weights), beside the outlines' own coverage, says how far apart they are, and with `--picture <file>` leaves both as raw 8-bit rows to look at.

mod table;
use swash::scale::ScaleContext;
use swash::FontRef;
use table::{build, chords, differences, distance, sample, whole, EM, PAGE_W, SPAN};
use vsf::types::Tensor;
use vsf::vsf_builder::VsfBuilder;
use vsf::{VsfSection, VsfType};

fn die(m: impl std::fmt::Display) -> ! {
    eprintln!("glyph-table: {m}");
    std::process::exit(1)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut pos, mut out, mut raw, mut check, mut picture, mut words) = (Vec::new(), None, false, None, None, String::from("Hamburgefonstiv 0123456789 @#&"));
    let mut i = 0;
    while i < a.len() {
        let v = || a.get(i + 1).cloned().unwrap_or_else(|| die(format!("{} wants a value", a[i])));
        match a[i].as_str() {
            "--raw" => raw = true,
            "--out" => (out, i) = (Some(v()), i + 1),
            "--check" => (check, i) = (Some(v().parse::<f32>().unwrap_or_else(|e| die(e))), i + 1),
            "--picture" => (picture, i) = (Some(v()), i + 1),
            "--words" => (words, i) = (v(), i + 1),
            _ => pos.push(a[i].clone()),
        }
        i += 1;
    }
    let [ttf, name] = pos.as_slice() else { die("usage: glyph-table <face.ttf> <name> [--out <table.vsf> [--raw]] [--check <px> [--words <text>] [--picture <file>]]") };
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
        // The page as it ships is its differences (`page_differences`); `--raw` writes the page itself (`page`), as it lies on a device after an install. The field's name says which.
        if raw {
            t.add_field("page", VsfType::t_u4(Tensor { shape: vec![rows, PAGE_W], data: page.clone() }));
        } else {
            let d = differences(&page);
            if whole(&d) != page {
                die("the differences do not sum back to the page");
            }
            t.add_field("page_differences", VsfType::t_u4(Tensor { shape: vec![rows, PAGE_W], data: d }));
        }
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
