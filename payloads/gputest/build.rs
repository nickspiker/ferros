//! The link (the payload's script, position-independent), and the queue test's band coder (input 14): ferros_clip's GPU kernel recorded on the host for the binned main's geometry, written as words for the test to load (RAW-VIDEO.md "On the GPU": the device never runs that compiler).

#[path = "../../crates/clip/src/gpu_kernel.rs"]
#[allow(dead_code)]
mod clip_kernel;
// The lettering kernel as the display records it, and what it reads (input 18).
#[path = "../display/src/gpu_layout.rs"]
#[allow(dead_code)]
mod gpu_layout;
#[path = "../display/src/gpu_kernel.rs"]
#[allow(dead_code)]
mod gpu_kernel;
#[path = "../display/src/gpu_deck.rs"]
#[allow(dead_code)]
mod gpu_deck;
#[path = "../display/src/gpu_letters.rs"]
#[allow(dead_code)]
mod gpu_letters;
#[path = "../../tools/glyph-table/src/table.rs"]
#[allow(dead_code)]
mod table;

use std::fmt::Write;

fn main() {
    let ld = std::path::Path::new("payloads/gputest/payload.ld");
    println!("cargo:rustc-link-arg=-T{}", ld.display());
    // Position-independent link: absolute addresses in data become .rela.dyn entries that ferros_sys::relocate() applies at entry (the vtables of `dyn` traits, for one — fontdue's outline builder faulted at an unrelocated one on 2026-10-16).
    println!("cargo:rustc-link-arg=-pie");
    println!("cargo:rustc-link-arg=--no-dynamic-linker");
    println!("cargo:rustc-link-arg=-z");
    println!("cargo:rustc-link-arg=norelro");
    // The absolute words live in .rodata; lld only leaves relocations in a read-only section with `-z notext`.
    println!("cargo:rustc-link-arg=-z");
    println!("cargo:rustc-link-arg=notext");
    println!("cargo:rerun-if-changed={}", ld.display());
    println!("cargo:rerun-if-changed=../../crates/clip/src/gpu_kernel.rs");
    let k = clip_kernel::kernel(4080, 0x1400);
    let mut s = String::new();
    let _ = write!(s, "/// ferros_clip's band coder for 4080 samples on G#1400-byte rows (build.rs).\npub const BAND_REGS64: bool = {};\npub static BAND_WORDS: &[u64] = &[", k.regs64);
    for x in &k.words {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\npub static BAND_CONSTS: &[u64] = &[");
    for x in &k.consts {
        let _ = write!(s, "{x},");
    }
    s.push_str("];\n");
    let dir = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(dir.join("band.rs"), s).expect("OUT_DIR is writable");
    letters(&dir);
}

/// The lettering test's cases (input 18): Oxanium's table made here as tools/glyph-table makes it, the display's lettering kernel recorded, and each case run in valhall's emulator for the pixels the device's GPU must give to the bit (tools/compose-check holds the emulator to the CPU's arithmetic for the first case).
/// A case is a line at a size and a tightness of its advances, lettered in front of the same random layer.
fn letters(dir: &std::path::Path) {
    use gpu_layout::tslot as ts;
    use valhall::sim::Memory;
    use valhall::tex::{self, Format, Plane, Sampler, Texture, Wrap};
    for f in ["../display/src/gpu_layout.rs", "../display/src/gpu_kernel.rs", "../display/src/gpu_deck.rs", "../display/src/gpu_letters.rs", "../../tools/glyph-table/src/table.rs", "../../assets/fonts/Oxanium-Regular+glyphs.ttf"] {
        println!("cargo:rerun-if-changed={f}");
    }
    let font = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/Oxanium-Regular+glyphs.ttf")).expect("the face");
    let (glyphs, page, rows) = table::build(swash::FontRef::from_index(&font, 0).expect("a face"));
    let k = gpu_letters::record();
    // The layer: `W` by `H` canvas pixels, random and of every opacity.
    const W: usize = 1 << 9;
    const H: usize = 1 << 7;
    const VA: u64 = 0x1000_0000;
    let (out_at, cols_at, recs_at, table_at, descs_at, plane_at, page_at) = (0usize, 1 << 19, (1 << 19) + (1 << 12), (1 << 19) + (1 << 14), (1 << 19) + (1 << 15), (1 << 19) + (1 << 16), 1 << 20);
    let va = |at: usize| VA + at as u64;
    let put32 = |mem: &mut Memory, at: usize, v: &[u32]| {
        for (i, x) in v.iter().enumerate() {
            mem.bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&x.to_le_bytes());
        }
    };
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rng = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut dst = vec![0u64; W * H];
    for p in dst.iter_mut() {
        let r = rng();
        let a = match r >> 62 {
            0 => 0,
            1 => 0xFFFF,
            _ => r >> 46 & 0xFFFF,
        };
        *p = (0..3).fold(a << 48, |acc, c| acc | (rng() % (a + 1)) << (16 * c));
    }
    let colour = 0xE000_D000_B000_9000u64;
    let page_bytes: Vec<u8> = page.iter().flat_map(|t| t.to_le_bytes()).collect();
    std::fs::write(dir.join("letters_page.bin"), &page_bytes).expect("OUT_DIR is writable");
    let mut s = String::new();
    let _ = write!(s, "pub struct Case {{ pub name: &'static str, pub rect: u64, pub grid: u64, pub scale: u64, pub groups: u32, pub cols: &'static [u16], pub recs: &'static [u32], pub want: &'static [u64] }}\n");
    let _ = write!(s, "pub const W: usize = {W};\npub const H: usize = {H};\npub const PAGE_ROWS: u32 = {rows};\npub const PAGE_W: u32 = {};\npub const COLOUR: u64 = {colour};\npub const REGS64: bool = {};\n", table::PAGE_W, k.regs64);
    let _ = write!(s, "pub static PAGE: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/letters_page.bin\"));\n");
    let list = |s: &mut String, name: &str, ty: &str, v: &mut dyn Iterator<Item = u64>| {
        let _ = write!(s, "pub static {name}: &[{ty}] = &[");
        for x in v {
            let _ = write!(s, "{x},");
        }
        s.push_str("];\n");
    };
    list(&mut s, "WORDS", "u64", &mut k.words.iter().copied());
    list(&mut s, "CONSTS", "u64", &mut k.consts.iter().copied());
    list(&mut s, "DST", "u64", &mut dst.iter().copied());
    // The cases: (name, the words, pixels an em, the pen's start, the baseline's row, the advances' part of the face's own, the rect).
    let cases: [(&str, &str, f32, f32, f32, f32, (usize, usize, usize, usize)); 4] = [
        ("21.3 px, advances at 0.8", "AVA fjord", 21.3, 3.4, 27.6, 0.8, (2, 3, 97, 38)),
        ("12 px", "Hamburgefonstiv 0123456789 @#&", 12., 5.25, 14.5, 1., (4, 1, 260, 22)),
        ("64 px, advances at 0.9", "AVA fjord", 64., 9.75, 80.25, 0.9, (3, 8, 420, 104)),
        ("160 px, off every edge of its rect", "fj", 160., 40.5, 150.5, 1., (60, 20, 200, 120)),
    ];
    let mut entries = String::new();
    for (i, (name, words, px, start, base, tight, (x0, y0, x1, y1))) in cases.into_iter().enumerate() {
        let mut mem = Memory { base: VA, bytes: vec![0; (1 << 20) + page_bytes.len()] };
        mem.bytes[page_at..].copy_from_slice(&page_bytes);
        put32(&mut mem, table_at, &tex::entry(va(descs_at), 2 * tex::DESC as u64));
        put32(&mut mem, descs_at, &Texture { format: Format::R16, width: table::PAGE_W as u32, height: rows as u32, plane: va(plane_at) }.words());
        put32(&mut mem, descs_at + tex::DESC, &Sampler { nearest: false, wrap: Wrap::Edge, normalized: false }.words());
        put32(&mut mem, plane_at, &Plane { format: Format::R16, width: table::PAGE_W as u32, height: rows as u32, row_bytes: 2 * table::PAGE_W as u32, texels: va(page_at) }.words());
        let scale = px / table::EM as f32;
        let (tpp, gain) = (1. / scale, 2. * table::SPAN as f32 * scale);
        // The records: a guard, a glyph each, a guard (gpu_layout.rs `tslot::GLYPHS`); a glyph with no ink is a box of one texel of the page's corner, which is the span outside.
        let mut recs: Vec<[f32; 8]> = vec![[0., 0., 0., 0., 1., 1., 0., 0.]];
        let mut pens = Vec::new();
        let mut pen = start;
        for c in words.chars() {
            let g = glyphs.iter().find(|g| g.ch == c).expect("the face has it");
            pens.push(pen);
            recs.push([pen + g.bearing.0 as f32 * scale, base - g.bearing.1 as f32 * scale, g.at.0 as f32, g.at.1 as f32, if g.at.2 == 0 { 1. } else { g.at.2 as f32 }, if g.at.3 == 0 { 1. } else { g.at.3 as f32 }, 0., 0.]);
            pen += g.advance as f32 / 64. * scale * tight;
        }
        recs.push([0., 0., 0., 0., 1., 1., 0., 0.]);
        // A column's glyph: the last whose pen is at or left of the column's centre (the first before any pen); its index is the record before it, record 0 being the guard.
        let cols: Vec<u16> = (x0..x1).map(|x| pens.iter().rposition(|&p| p <= x as f32 + 0.5).unwrap_or(0) as u16).collect();
        for (j, c) in cols.iter().enumerate() {
            mem.bytes[cols_at + 2 * j..cols_at + 2 * j + 2].copy_from_slice(&c.to_le_bytes());
        }
        let rec_words: Vec<u32> = recs.iter().flat_map(|r| r.map(f32::to_bits)).collect();
        put32(&mut mem, recs_at, &rec_words);
        for (j, p) in dst.iter().enumerate() {
            mem.bytes[out_at + 8 * j..out_at + 8 * j + 8].copy_from_slice(&p.to_le_bytes());
        }
        let blocks = ((x1 - x0) as u32).div_ceil(16);
        let groups = (y1 - y0) as u32 * blocks;
        let rect = (x0 as u64 | (y0 as u64) << 16) | (x1 as u64 | (y1 as u64) << 16) << 32;
        let grid = blocks as u64 | ((1. / blocks as f32).to_bits() as u64) << 32;
        let sc = tpp.to_bits() as u64 | (gain.to_bits() as u64) << 32;
        let mut u = [0u64; 64];
        u[ts::OUT as usize] = va(out_at);
        u[ts::RECT as usize] = rect;
        u[ts::GRID as usize] = grid;
        u[ts::SCREEN as usize] = W as u64;
        u[ts::COLS as usize] = va(cols_at);
        u[ts::GLYPHS as usize] = va(recs_at);
        u[ts::SCALE as usize] = sc;
        u[ts::COLOUR as usize] = colour;
        u[ts::PAGE as usize] = valhall::tex_handle(0, 0, 0, 1);
        let nu = ts::RESERVED as usize + k.consts.len();
        u[ts::RESERVED as usize..nu].copy_from_slice(&k.consts);
        let srt = tex::srt(va(table_at), 1);
        for g in 0..groups * 16 {
            valhall::sim::run_srt(&k.words, &u[..nu], [g, 0], &mut mem, srt);
        }
        list(&mut s, &format!("COLS_{i}"), "u16", &mut cols.iter().map(|&c| c as u64));
        list(&mut s, &format!("RECS_{i}"), "u32", &mut rec_words.iter().map(|&c| c as u64));
        list(&mut s, &format!("WANT_{i}"), "u64", &mut (0..W * H).map(|j| u64::from_le_bytes(mem.bytes[out_at + 8 * j..out_at + 8 * j + 8].try_into().unwrap())));
        let _ = write!(entries, "Case {{ name: {name:?}, rect: {rect}, grid: {grid}, scale: {sc}, groups: {groups}, cols: COLS_{i}, recs: RECS_{i}, want: WANT_{i} }},");
    }
    let _ = write!(s, "pub static CASES: &[Case] = &[{entries}];\n");
    std::fs::write(dir.join("letters.rs"), s).expect("OUT_DIR is writable");
}
