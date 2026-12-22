//! What the keys' kernel (gpu_keys.rs) reads, made from a honeycomb keyboard as it stands (docs/GPU.md "The keys"; owner, 2026-12-22: "I'd like as much as possible on the GPU").
//! One place for it: the display fills its block from here, and tools/compose-check runs the kernel over the same fill and holds it to its reference and to honeycomb's own geometry.
//! The CPU's share is a record a key, a record a label's glyph, a column's glyph for each of the five rows of keys, and two numbers a column; nothing here touches a pixel.
//! A key's greys are honeycomb's (`KEY`, `LIT`, `BAR_KEY`, `BEVEL`, its tints), the rule `draw_key` draws by; the caller turns a working value into the layer's code.

use crate::gpu_layout::{key as kw, KEY_WORDS};
use honeycomb::{Key, Keyboard, Label, Shift};

/// The records the keys take (gpu_layout.rs `KEY_RECORDS`).
pub const KEYS: usize = crate::gpu_layout::KEY_RECORDS;
/// A glyph's record's words (gpu_layout.rs `LETTER_WORDS`).
const GW: usize = crate::gpu_layout::LETTER_WORDS as usize;

/// A glyph of the face's table (tools/glyph-table): its character, its box in the page (x, y, w, h, texels), the box's left edge from the pen and its top above the baseline (texels), and the pen's move (2^-6 of a texel).
#[derive(Clone, Copy)]
pub struct Metric {
    pub ch: char,
    pub at: [u16; 4],
    pub bearing: (i16, i16),
    pub advance: i32,
}

/// A face's table as the fill needs it: the texels an em, the distance's span in texels, and its glyphs.
pub struct Face<'a> {
    pub em: f32,
    pub span: f32,
    pub glyphs: &'a [Metric],
}

/// Where the fill goes: the keys' records (`KEYS` × `KEY_WORDS` u32), the glyphs' records (8 f32 each, as many as the labels need and four guards more), a u16 a column for each of the five rows (5 × the width), and two f32 a column (2 × the width).
pub struct Room<'a> {
    pub keys: &'a mut [u32],
    pub glyphs: &'a mut [f32],
    pub cols: &'a mut [u16],
    pub colt: &'a mut [f32],
}

/// The kernel's numbers that are not tables (gpu_layout.rs `kslot`): the pitches with their reciprocals, the top row's centre line with a key's half width, the bar's foot, the shift's mark and its colour, each as its uniform slot holds it; and how many labels' characters the face had no glyph for.
pub struct Numbers {
    pub pitch_x: u64,
    pub pitch_y: u64,
    pub top: u64,
    pub foot: u64,
    pub mark: u64,
    pub mark_size: u64,
    pub mark_colour: u64,
    pub missing: usize,
}

/// A grey's canvas pixel, whole: each channel's code, α the marker.
fn px(c: [u64; 3]) -> u64 {
    c[0] | c[1] << 16 | c[2] << 32 | 0xFFFF << 48
}

/// The fill for `kb` as it stands, the keys whose bit is set in `lit` drawn lit (bit `Keyboard::tint_index`), `code` a working value's code in the layer.
/// `surround`: the black surround behind the keys (the system keyboard's, WINDOWS.md "The keyboard"); without it the gaps between the keys are empty and show what is behind the layer (the attest screen's own ground).
/// None when the labels' glyphs outgrow `room.glyphs`: the labels are the host's words, and the room is what the caller had for them.
pub fn fill(kb: &Keyboard, w: usize, lit: u64, surround: bool, face: &Face, code: &dyn Fn(u64) -> u64, room: Room) -> Option<Numbers> {
    let Room { keys, glyphs, cols, colt } = room;
    let q = |v: i64| v as f32 / 256.;
    let (pitch_x, pitch_y) = (q(kb.hex_at(1).0 - kb.hex_at(0).0), q(kb.hex_at(10).1 - kb.hex_at(0).1));
    let (cy0, a) = (q(kb.hex_at(0).1), q(kb.hex_radii().0));
    let mid = (w as i64) << 7;
    let bar1 = q(kb.bar_span(mid).1 - kb.sag(mid));
    let pair = |a: f32, b: f32| a.to_bits() as u64 | (b.to_bits() as u64) << 32;
    let key_of = |r: usize, c: usize| if r == 4 { Key::Bar(honeycomb::BAR_OF[c]) } else { Key::Hex(10 * r - r / 2 + c) };
    let tinted = |key: Key, v: u64| -> [u64; 3] {
        match &kb.tint {
            Some(t) => t[Keyboard::tint_index(key)].map(|f| code(v * f as u64 >> 14)),
            None => [code(v); 3],
        }
    };
    let guard = [0f32, 0., 0., 0., 1., 1., 0., 0.];
    // The glyphs' records so far; record 0 the first guard.
    let mut ng = 0usize;
    let push = |g: [f32; GW], glyphs: &mut [f32], ng: &mut usize| -> Option<()> {
        // WHY the test: how many glyphs the labels take is the host's words' doing, and the room is the caller's; past it the fill is refused, never written past the slice.
        if (*ng + 1) * GW > glyphs.len() {
            return None;
        }
        glyphs[*ng * GW..(*ng + 1) * GW].copy_from_slice(&g);
        *ng += 1;
        Some(())
    };
    push(guard, glyphs, &mut ng)?;
    // Each row's glyphs' records, [first, past the last).
    let mut rows = [(0usize, 0usize); 5];
    let (mut mark, mut mark_colour, mut missing) = ([0f32; 3], 0u64, 0usize);
    for r in 0..5 {
        rows[r].0 = ng;
        for c in 0..10 - (r & 1) {
            let key = key_of(r, c);
            let k = 10 * r - r / 2 + c;
            // The bar's cells after a key's first repeat its record and add no label.
            let first_cell = r < 4 || c == 0 || key_of(r, c - 1) != key;
            let sh = kb.shown(key);
            let hex = matches!(key, Key::Hex(_));
            // `draw_key`'s greys: a key with nothing on it is lit by no finger.
            let on = (lit >> Keyboard::tint_index(key) & 1 != 0) || sh.on;
            let rest = if hex && sh.label != Label::None { honeycomb::KEY } else { honeycomb::BAR_KEY };
            let g = if on && !(hex && sh.label == Label::None) { honeycomb::LIT } else { rest };
            let b2 = honeycomb::BEVEL * honeycomb::BEVEL;
            let (tl, half) = ((g * g + b2).isqrt(), (g * g + b2 / 2).isqrt());
            let lines = [tl, half, g * g / half, g * g / tl];
            let (left, right) = match key {
                Key::Hex(h) => (q(kb.hex_at(h).0) - a, q(kb.hex_at(h).0) + a),
                Key::Bar(b) => (q(kb.bar_sides(b).0), q(kb.bar_sides(b).1)),
                Key::None => unreachable!(),
            };
            let size = sh.size as f32;
            let scale = size / face.em;
            let mut ch4 = [0u8; 4];
            let text: &str = match sh.label {
                Label::Char(ch) => ch.encode_utf8(&mut ch4),
                Label::Word(t) => t,
                Label::Up(shift) => {
                    if first_cell {
                        mark = [q(sh.cx), q(sh.cy), size];
                        // The ▲ by the shift's state (`draw_key`): the label's grey off, white once, black in caps lock.
                        mark_colour = px([code(match shift {
                            Shift::Off => honeycomb::LABEL as u64,
                            Shift::Once => honeycomb::WHITE,
                            Shift::Lock => 0,
                        }); 3]);
                    }
                    ""
                }
                Label::None => "",
            };
            let find = |ch: char| face.glyphs.iter().find(|g| g.ch == ch);
            let mut lettered = false;
            if first_cell {
                // The word centred on the key's label place, its baseline 0.35 of its size under it.
                let width: f32 = text.chars().filter_map(find).map(|g| g.advance as f32 / 64. * scale).sum();
                let mut pen = q(sh.cx) - width / 2.;
                for ch in text.chars() {
                    let Some(g) = find(ch) else {
                        missing += 1;
                        continue;
                    };
                    // A glyph with no ink is a box of one texel of the page's corner, which is the span outside.
                    let (bw, bh) = (if g.at[2] == 0 { 1. } else { g.at[2] as f32 }, if g.at[3] == 0 { 1. } else { g.at[3] as f32 });
                    // Word 6, which the kernel does not read: where the glyph's slot of columns starts, the key's left side for a label's first glyph (the columns' pass below reads it).
                    let start = if lettered { pen } else { left };
                    push([pen + g.bearing.0 as f32 * scale, q(sh.cy) + 0.35 * size - g.bearing.1 as f32 * scale, g.at[0] as f32, g.at[1] as f32, bw, bh, start, 0.], glyphs, &mut ng)?;
                    pen += g.advance as f32 / 64. * scale;
                    lettered = true;
                }
            } else {
                // A later cell of a bar key: lettered as its key's first cell is, whose record it repeats.
                lettered = f32::from_bits(keys[(k - 1) * KEY_WORDS as usize + kw::GAIN as usize]) != 0.;
            }
            let rec = &mut keys[k * KEY_WORDS as usize..(k + 1) * KEY_WORDS as usize];
            let mut put = |n: i16, v: u64| (rec[n as usize], rec[n as usize + 1]) = (v as u32, (v >> 32) as u32);
            put(kw::FACE, px(tinted(key, g)));
            for (i, l) in lines.iter().enumerate() {
                put(kw::LINES + 2 * i as i16, px(tinted(key, *l)));
            }
            // A key with no label letters nothing: its label's colour is nothing, whatever its columns name.
            put(kw::LABEL, if lettered { px([code(honeycomb::LABEL as u64); 3]) } else { 0 });
            rec[kw::LEFT as usize] = left.to_bits();
            rec[kw::RIGHT as usize] = right.to_bits();
            rec[kw::TPP as usize] = (if lettered { 1. / scale } else { 1. }).to_bits();
            rec[kw::GAIN as usize] = (if lettered { 2. * face.span * scale } else { 0. }).to_bits();
        }
        rows[r].1 = ng;
        push(guard, glyphs, &mut ng)?;
    }
    push(guard, glyphs, &mut ng)?;
    // A column's glyph in a row: the last whose slot starts at or left of the column's centre, the row's first before any; a row with none names the last guards. What is stored is the record before it.
    for r in 0..5 {
        let (g0, g1) = rows[r];
        for x in 0..w {
            let centre = x as f32 + 0.5;
            let named = (g0..g1).rev().find(|&i| glyphs[i * GW + 6] <= centre).or((g0 < g1).then_some(g0)).unwrap_or(ng - 2);
            cols[r * w + x] = (named - 1) as u16;
        }
    }
    for x in 0..w {
        let fx = ((x as i64) << 8) + 128;
        colt[2 * x] = q(kb.sag(fx));
        // No surround: its top a row no glass reaches (2^30), so its share is nothing in every pixel.
        colt[2 * x + 1] = if surround { q(kb.surround_top(fx)) } else { (1u32 << 30) as f32 };
    }
    Some(Numbers { pitch_x: pair(pitch_x, 1. / pitch_x), pitch_y: pair(pitch_y, 1. / pitch_y), top: pair(cy0, a), foot: pair(bar1, 0.), mark: pair(mark[0], mark[1]), mark_size: pair(mark[2], 0.), mark_colour, missing })
}
