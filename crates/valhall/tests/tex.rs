//! The texture descriptors (valhall::tex) against the words worked out by hand from Mesa's layouts, and the texture instructions run through the emulator over them (2026-12-10; not yet run on the device, whose filter the emulator's is a model of).
#![cfg(feature = "sim")]

use valhall::sim::{run_srt, Memory};
use valhall::tex::{self, unorm, Format, Plane, Sampler, Texture, Wrap};
use valhall::*;

const BASE: u64 = 0x8000_0000;
/// Where the test lays things in its memory: the resource table, its one descriptor table, the plane's descriptor, the texels, the output.
const TABLE: u64 = BASE;
const DESCS: u64 = BASE + 0x100;
const PLANE: u64 = BASE + 0x400;
const TEXELS: u64 = BASE + 0x1000;
const OUT: u64 = BASE + 0x1_0000;
/// The descriptor table: the texture, then the samplers.
const SAMPLERS: [Sampler; 5] = [
    Sampler { nearest: false, wrap: Wrap::Edge, normalized: false },
    Sampler { nearest: true, wrap: Wrap::Edge, normalized: false },
    Sampler { nearest: false, wrap: Wrap::Repeat, normalized: true },
    Sampler { nearest: false, wrap: Wrap::Mirror, normalized: false },
    Sampler { nearest: true, wrap: Wrap::Repeat, normalized: true },
];

fn put(mem: &mut Memory, at: u64, words: &[u32]) {
    for (i, &w) in words.iter().enumerate() {
        mem.write32(at + 4 * i as u64, w);
    }
}

/// A memory holding a texture of `width` by `height` in `format`, its rows `row_bytes` apart, texel (x, y)'s channel c being `value(x, y, c)`; its resource table's register.
fn scene(format: Format, width: u32, height: u32, row_bytes: u32, value: impl Fn(u32, u32, u32) -> u16) -> (Memory, u64) {
    let mut mem = Memory { base: BASE, bytes: vec![0xEE; 0x2_0000] };
    put(&mut mem, TABLE, &tex::entry(DESCS, (tex::DESC * (1 + SAMPLERS.len())) as u64));
    put(&mut mem, DESCS, &Texture { format, width, height, plane: PLANE }.words());
    for (i, s) in SAMPLERS.iter().enumerate() {
        put(&mut mem, DESCS + (tex::DESC * (1 + i)) as u64, &s.words());
    }
    put(&mut mem, PLANE, &Plane { format, width, height, row_bytes, texels: TEXELS }.words());
    for y in 0..height {
        for x in 0..width {
            for c in 0..format.channels() {
                let at = (TEXELS + (y * row_bytes + x * format.texel_bytes() + 2 * c) as u64 - BASE) as usize;
                mem.bytes[at..at + 2].copy_from_slice(&value(x, y, c).to_le_bytes());
            }
        }
    }
    (mem, tex::srt(TABLE, 1))
}

/// A kernel that samples at s = x · scale + offset (x the global id) and t, thru the handle in uniform 3, and stores the channels `mask` names, 16 bytes an invocation.
fn sampler_kernel(mask: u8) -> Vec<u64> {
    let mut k = Kernel::<16>::new();
    k.u32_to_f32(r(0), r(60));
    k.fma_f32(r(0), r(0), u(1).w0(), u(1).w1());
    k.mov_i32(r(1), u(2).w0());
    k.tex_single_2d(r(4), mask, r(0), u(3), Slot::S0).wait(Slot::S0);
    k.shaddx_u64(pair(2), u(0), pair(60), 4);
    for c in 0..mask.count_ones() as u8 {
        let p = k.store_i32(r(4 + c), pair(2), 4 * c as i16, Slot::S0);
        if c + 1 == mask.count_ones() as u8 {
            p.end();
        }
    }
    k.finish().to_vec()
}

/// `n` invocations of the sampler kernel along x: each one's first stored word as an f32.
fn row(mem: &mut Memory, srt: u64, sampler: u32, n: u32, scale: f32, offset: f32, t: f32) -> Vec<f32> {
    let words = sampler_kernel(1);
    let uniforms = [OUT, scale.to_bits() as u64 | (offset.to_bits() as u64) << 32, t.to_bits() as u64, tex_handle(0, 0, 0, 1 + sampler)];
    (0..n)
        .map(|x| {
            run_srt(&words, &uniforms, [x, 0], mem, srt);
            f32::from_bits(mem.read32(OUT + 16 * x as u64))
        })
        .collect()
}

/// Each descriptor's words against the fields' places in genxml/v11.xml, worked out by hand, and each read back as it was written.
#[test]
fn the_descriptors_words() {
    // Texture: kind 2, 2D (2 at bit 4), the pixel format (R16 UNORM 164 at bit 12, order RGB1 16) at bit 10; 64 by 32 less one each; the swizzle each channel its own; the plane's address.
    let t = Texture { format: Format::R16, width: 64, height: 32, plane: 0x12_3456_7880 };
    assert_eq!(t.words(), [0x2900_4022, 0x001F_003F, 0x688, 0, 0x3456_7880, 0x12, 0, 0]);
    assert_eq!(Texture::read(t.words()), Ok(t));
    let t4 = Texture { format: Format::Rgba16, width: 1 << 16, height: 1, plane: 0x40 };
    assert_eq!(t4.words(), [0x2F00_0022, 0x0000_FFFF, 0x688, 0, 0x40, 0, 0, 0]);
    assert_eq!(Texture::read(t4.words()), Ok(t4));
    // Plane: kind 10, generic (1 at bit 4), rows (2 at bit 8), RAW16 (1 at bit 24); 32 rows of 256 bytes; the texels' address in 48 bits; the stride; the size less one each way.
    let p = Plane { format: Format::R16, width: 64, height: 32, row_bytes: 256, texels: 0x1234_5678_9000 };
    assert_eq!(p.words(), [0x0100_021A, 0x2000, 0x5678_9000, 0x1234, 256, 0, 0, 0x001F_003F]);
    assert_eq!(Plane::read(p.words()), Ok(p));
    let p4 = Plane { format: Format::Rgba16, width: 3, height: 2, row_bytes: 24, texels: 0x8000_0000 };
    assert_eq!(p4.words()[0], 0x0300_021A);
    assert_eq!(Plane::read(p4.words()), Ok(p4));
    // Sampler: kind 1, the wrap (edge, 9) at bits 8, 12 and 16, round to nearest even (bit 21) for the linear one, seamless (23), normalized (25); nearest at bits 27 and 28.
    let s = Sampler { nearest: false, wrap: Wrap::Edge, normalized: true };
    assert_eq!(s.words(), [0x02A9_9901, 0, 0, 0, 0, 0, 0, 0]);
    let n = Sampler { nearest: true, wrap: Wrap::Edge, normalized: true };
    assert_eq!(n.words()[0], 0x1A89_9901);
    for s in SAMPLERS {
        assert_eq!(Sampler::read(s.words()), Ok(s));
    }
    // A resource table's entry: the address in 56 bits, "contains descriptors" at word 1 bit 24, the bytes; the register its address and its count.
    assert_eq!(tex::entry(0x12_3456_7880, 64), [0x3456_7880, 0x0100_0012, 64, 0]);
    assert_eq!(tex::entry_read(tex::entry(0x12_3456_7880, 64)), Some((0x12_3456_7880, 64)));
    assert_eq!(tex::entry_read(tex::entry(0, 0)), None);
    assert_eq!(tex::srt(0x8000_0040, 3), 0x8000_0043);
    // One kind is not read as another.
    assert!(Texture::read(s.words()).is_err() && Sampler::read(t.words()).is_err() && Plane::read(t.words()).is_err());
}

/// A linear sample at a texel's centre is the texel, halfway to the next is their mean, and between it runs in 2^-8 of a texel; off the edge it is the edge's texel.
#[test]
fn a_linear_sample_runs_between_the_texels() {
    let value = |x: u32, _: u32, _: u32| [0u16, 65535, 4096, 4097, 30000, 1, 0, 65535][x as usize];
    let (mut mem, srt) = scene(Format::R16, 8, 1, 16, value);
    // Texel centres, in texels: s = x + 0.5.
    let at = row(&mut mem, srt, 0, 8, 1., 0.5, 0.5);
    for x in 0..8 {
        assert_eq!(at[x as usize], unorm(value(x, 0, 0)), "texel {x}");
    }
    // Halfway between texel 2 and 3 (4096 and 4097) and between 0 and 1.
    let half = row(&mut mem, srt, 0, 3, 1., 1., 0.5);
    assert_eq!(half[0], 0.5);
    assert_eq!(half[2], (4096.5f64 / 65535.) as f32);
    // From texel 0's centre to texel 1's in 2^-10 steps: the weight moves every four, 256 steps of 1/256 from 0 to 1, never back.
    let ramp = row(&mut mem, srt, 0, 1025, 1. / 1024., 0.5, 0.5);
    assert_eq!((ramp[0], ramp[1024]), (0., 1.));
    let mut distinct = 1;
    for i in 1..1025 {
        assert!(ramp[i] >= ramp[i - 1], "step {i} goes back");
        distinct += (ramp[i] != ramp[i - 1]) as u32;
    }
    assert_eq!(distinct, 257);
    // Off either edge: the edge's texel.
    let off = row(&mut mem, srt, 0, 2, 40., -20., 0.5);
    assert_eq!(off, [unorm(value(0, 0, 0)), unorm(value(7, 0, 0))]);
}

/// A nearest sample is the texel the place falls in, to the texel's last 2^-8; repeat and mirror wrap as they say; normalized coordinates run 0 to 1.
#[test]
fn nearest_and_the_wraps() {
    let value = |x: u32, y: u32, _: u32| (1000 * (x + 1) + 10 * y) as u16;
    let (mut mem, srt) = scene(Format::R16, 4, 2, 8, value);
    // Nearest, in texels, rows 0 and 1: 16 places a quarter texel apart.
    for y in 0..2 {
        let got = row(&mut mem, srt, 1, 16, 0.25, 0.125, y as f32 + 0.5);
        for (i, v) in got.iter().enumerate() {
            assert_eq!(*v, unorm(value(i as u32 / 4, y, 0)), "place {i} of row {y}");
        }
    }
    // Nearest and repeat, normalized: s from -1 to 2 in quarters of the texture's four texels, so texel (i mod 4) twelve times.
    let got = row(&mut mem, srt, 4, 12, 0.25, -1. + 0.125, 0.25);
    for (i, v) in got.iter().enumerate() {
        assert_eq!(*v, unorm(value(i as u32 % 4, 0, 0)), "repeat {i}");
    }
    // Linear and repeat, normalized, at s = 0: halfway between the last texel and the first.
    let got = row(&mut mem, srt, 2, 1, 0., 0., 0.25);
    assert_eq!(got[0], ((value(3, 0, 0) as f64 + value(0, 0, 0) as f64) / 2. / 65535.) as f32);
    // Linear and mirror, in texels, at the centres from -4 to 8: 3 2 1 0, 0 1 2 3, 3 2 1 0.
    let got = row(&mut mem, srt, 3, 12, 1., -3.5, 0.5);
    let order = [3, 2, 1, 0, 0, 1, 2, 3, 3, 2, 1, 0];
    for (i, v) in got.iter().enumerate() {
        assert_eq!(*v, unorm(value(order[i], 0, 0)), "mirror {i}");
    }
    // Between the rows: halfway down, at a texel's centre across.
    let got = row(&mut mem, srt, 0, 4, 1., 0.5, 1.);
    for (x, v) in got.iter().enumerate() {
        assert_eq!(*v, ((value(x as u32, 0, 0) as f64 + value(x as u32, 1, 0) as f64) / 2. / 65535.) as f32, "column {x}");
    }
}

/// Four channels, and the channels a mask leaves out: the ones it names land in registers one after another.
#[test]
fn four_channels_and_a_mask() {
    let value = |x: u32, y: u32, c: u32| (x * 4096 + y * 256 + c * 16 + 1) as u16;
    let (mut mem, srt) = scene(Format::Rgba16, 5, 3, 64, value);
    let uniforms = |t: f32| [OUT, 1f32.to_bits() as u64 | (0.5f32.to_bits() as u64) << 32, t.to_bits() as u64, tex_handle(0, 0, 0, 2)];
    for (mask, channels) in [(0xFu8, &[0u32, 1, 2, 3][..]), (0b1010, &[1, 3]), (0b0100, &[2])] {
        let words = sampler_kernel(mask);
        for y in 0..3 {
            for x in 0..5 {
                run_srt(&words, &uniforms(y as f32 + 0.5), [x, 0], &mut mem, srt);
                for (i, &c) in channels.iter().enumerate() {
                    assert_eq!(f32::from_bits(mem.read32(OUT + 16 * x as u64 + 4 * i as u64)), unorm(value(x, y, c)), "mask {mask:04b} texel ({x}, {y}) channel {c}");
                }
            }
        }
    }
    // One channel's texture read as four: green and blue 0, alpha 1.
    let (mut mem, srt) = scene(Format::R16, 2, 1, 4, |x, _, _| 20000 + x as u16);
    run_srt(&sampler_kernel(0xF), &uniforms(0.5), [1, 0], &mut mem, srt);
    let got: Vec<f32> = (0..4).map(|i| f32::from_bits(mem.read32(OUT + 16 + 4 * i))).collect();
    assert_eq!(got, [unorm(20001), 0., 0., 1.]);
}

/// A fetch is the texel at its two integers, with no sampler read.
#[test]
fn a_fetch_is_the_texel() {
    let value = |x: u32, y: u32, _: u32| (x * 100 + y * 7 + 3) as u16;
    let (mut mem, srt) = scene(Format::R16, 6, 4, 12, value);
    let mut k = Kernel::<16>::new();
    k.mov_i32(r(0), r(60));
    k.mov_i32(r(1), u(2).w0());
    k.tex_fetch_2d(r(4), 1, r(0), u(3), Slot::S0).wait(Slot::S0);
    k.shaddx_u64(pair(2), u(0), pair(60), 2);
    k.store_i32(r(4), pair(2), 0, Slot::S0).end();
    let words = k.finish().to_vec();
    for y in 0..4u32 {
        // The handle's sampler names a descriptor past the table: a fetch reads none.
        let uniforms = [OUT, 0, y as u64, tex_handle(0, 0, 0, 900)];
        for x in 0..6 {
            run_srt(&words, &uniforms, [x, 0], &mut mem, srt);
            assert_eq!(f32::from_bits(mem.read32(OUT + 4 * x as u64)), unorm(value(x, y, 0)), "texel ({x}, {y})");
        }
    }
}

/// What the emulator refuses, each by name: a run with no resource table, a table past the resource table's count, a descriptor past its table's bytes, a sampler named where a texture is meant, a fetch outside the texture.
#[test]
fn what_the_emulator_refuses() {
    let refused = |handle: u64, srt: Option<u64>, s: f32| -> String {
        let (mut mem, table) = scene(Format::R16, 4, 1, 8, |x, _, _| x as u16);
        let words = sampler_kernel(1);
        let uniforms = [OUT, 0f32.to_bits() as u64 | (s.to_bits() as u64) << 32, 0.5f32.to_bits() as u64, handle];
        let e = std::panic::catch_unwind(move || run_srt(&words, &uniforms, [0, 0], &mut mem, srt.unwrap_or(table))).expect_err("the run was taken");
        e.downcast_ref::<String>().cloned().unwrap_or_default()
    };
    assert!(refused(tex_handle(0, 0, 0, 1), Some(0), 0.5).contains("no resource table"));
    assert!(refused(tex_handle(1, 0, 0, 1), None, 0.5).contains("table 1 of a resource table of 1"));
    assert!(refused(tex_handle(0, 6, 0, 1), None, 0.5).contains("descriptor 6 of a table"));
    assert!(refused(tex_handle(0, 1, 0, 1), None, 0.5).contains("not a texture descriptor"));
    assert!(refused(tex_handle(0, 0, 0, 0), None, 0.5).contains("not a sampler descriptor"));
    assert!(refused(tex_handle(0, 0, 0, 1), None, f32::NAN).contains("not finite"));
}

/// A place given in 2^-12 of a texel goes to 2^-8 as the emulator takes an f32's: to the nearest with a tie to the even one for a linear filter, down for a nearest one, either side of 0.
#[test]
fn a_place_in_4096ths() {
    for p in -70000i64..70000 {
        let x = p as f64 / 4096. * 256.;
        assert_eq!(tex::fixed(p, false), x.round_ties_even() as i64, "linear {p}");
        assert_eq!(tex::fixed(p, true), x.floor() as i64, "nearest {p}");
    }
}

/// gputest's sampling kernel (payloads/gputest `sample_kernel`, input 17), instruction for instruction: invocation g of a grid 2^shift across is the place (g mod 2^shift, g >> shift), sampled at x · step + start each way or fetched, the channels `mask` names stored at uniform 0 + g · 2^`out_log2`.
fn gputest_kernel(mask: u8, fetch: bool, out_log2: u8) -> Vec<u64> {
    let mut k = Kernel::<32>::new();
    k.rshift_or_i32(r(13), r(60), u(1).w0(), Byte::B0, Lut::ZERO);
    k.lshift_or_i32(r(12), r(13), u(1).w0(), Byte::B0, Lut::ZERO);
    k.isub_s32(r(12), r(60), r(12));
    if fetch {
        k.mov_i32(r(0), r(12));
        k.mov_i32(r(1), r(13));
        k.tex_fetch_2d(r(4), mask, r(0), u(4), Slot::S0).wait(Slot::S0);
    } else {
        k.u32_to_f32(r(12), r(12));
        k.u32_to_f32(r(13), r(13));
        k.fma_f32(r(0), r(12), u(2).w0(), u(2).w1());
        k.fma_f32(r(1), r(13), u(3).w0(), u(3).w1());
        k.tex_single_2d(r(4), mask, r(0), u(4), Slot::S0).wait(Slot::S0);
    }
    k.shaddx_u64(pair(2), u(0), pair(60), out_log2);
    let n = mask.count_ones() as u8;
    for c in 0..n {
        let p = k.store_i32(r(4 + c), pair(2), 4 * c as i16, Slot::S0);
        if c + 1 == n {
            p.end();
        }
    }
    k.finish().to_vec()
}

/// What gputest's input 17 compares the device with, run here first: its kernel over its lattice of places given in 2^-12 of a texel (off every edge), thru the emulator, against the model taken as integers (`tex::fixed`, `tex::linear`, `tex::nearest`), every value the same bits: linear, nearest, linear with repeat in normalized coordinates, a fetch, four channels.
/// So a difference on the device is the device's filter, not the test's arithmetic: the kernel's f32 holds each place exactly.
#[test]
fn gputests_lattice_is_the_model() {
    let gradient = |x: i64, y: i64| (x * 40503 + y * 30011 + x * y * 977 + 12345) as u16;
    let (mut mem, srt) = scene(Format::R16, 64, 64, 128, |x, y, _| gradient(x as i64, y as i64));
    let uniforms = |shift: u32, step: (i64, i64), start: (i64, i64), norm: f32, handle: u64| {
        let f = |a: i64, b: i64| ((a as f32 / (4096. * norm)).to_bits() as u64) | ((b as f32 / (4096. * norm)).to_bits() as u64) << 32;
        [OUT, shift as u64, f(step.0, start.0), f(step.1, start.1), handle]
    };
    let (step, start) = ((2731i64, 2099i64), (-2 * 4096i64, -3000i64));
    let texel = |x: i64, y: i64| [gradient(x, y), 0, 0, 65535];
    let k1 = gputest_kernel(1, false, 2);
    // SAMPLERS: 0 linear, edge, texels; 1 nearest, edge, texels; 2 linear, repeat, normalized.
    for (sampler, nearest, wrap, norm) in [(0u32, false, Wrap::Edge, 1f32), (1, true, Wrap::Edge, 1.), (2, false, Wrap::Repeat, 64.)] {
        let u = uniforms(7, step, start, norm, tex_handle(0, 0, 0, 1 + sampler));
        for g in 0..1u32 << 14 {
            run_srt(&k1, &u, [g, 0], &mut mem, srt);
            let (x, y) = ((g & 127) as i64, (g >> 7) as i64);
            let (fx, fy) = (tex::fixed(x * step.0 + start.0, nearest), tex::fixed(y * step.1 + start.1, nearest));
            let m = if nearest { tex::nearest(fx, fy, (64, 64), wrap, texel) } else { tex::linear(fx, fy, (64, 64), wrap, texel) }[0];
            assert_eq!(mem.read32(OUT + 4 * g as u64), m.to_bits(), "sampler {sampler} place {g}");
        }
    }
    let kf = gputest_kernel(1, true, 2);
    let u = uniforms(6, (0, 0), (0, 0), 1., tex_handle(0, 0, 0, 1));
    for g in 0..1u32 << 12 {
        run_srt(&kf, &u, [g, 0], &mut mem, srt);
        assert_eq!(mem.read32(OUT + 4 * g as u64), unorm(gradient((g & 63) as i64, (g >> 6) as i64)).to_bits(), "fetch {g}");
    }
    // Four channels, at the centres and halfway between them, off the edges too.
    let four = |x: i64, y: i64| -> [u16; 4] { core::array::from_fn(|c| (x * 4096 + y * 256 + c as i64 * 16 + 1) as u16) };
    let (mut mem, srt) = scene(Format::Rgba16, 8, 8, 64, |x, y, c| four(x as i64, y as i64)[c as usize]);
    let k4 = gputest_kernel(0xF, false, 4);
    let u = uniforms(5, (2048, 2048), (-4096, -4096), 1., tex_handle(0, 0, 0, 1));
    for g in 0..1u32 << 10 {
        run_srt(&k4, &u, [g, 0], &mut mem, srt);
        let (fx, fy) = (tex::fixed((g & 31) as i64 * 2048 - 4096, false), tex::fixed((g >> 5) as i64 * 2048 - 4096, false));
        let m = tex::linear(fx, fy, (8, 8), Wrap::Edge, four);
        for c in 0..4 {
            assert_eq!(mem.read32(OUT + 16 * g as u64 + 4 * c as u64), m[c].to_bits(), "four channels place {g} channel {c}");
        }
    }
    // The corners as input 17 runs them: texel (x, y) is all of channel x + 2y, so the four channels are the four weights: the far one's the product rounded to 8 bits, the rest by the fractions' sums.
    let (mut mem, srt) = scene(Format::Rgba16, 2, 2, 16, |x, y, c| if c == x + 2 * y { 65535 } else { 0 });
    // 2^16 places of 16 bytes from OUT.
    mem.bytes.resize((OUT - BASE) as usize + (16 << 16), 0);
    for (sampler, norm) in [(0u32, 1f32), (2, 2.)] {
        let u = uniforms(8, (16, 16), (2048, 2048), norm, tex_handle(0, 0, 0, 1 + sampler));
        for g in 0..1u32 << 16 {
            run_srt(&k4, &u, [g, 0], &mut mem, srt);
            let (a, b) = (g & 255, g >> 8);
            let w = (a * b + 128) >> 8;
            let p = [256 + w - a - b, a - w, b - w, w];
            for c in 0..4 {
                assert_eq!(f32::from_bits(mem.read32(OUT + 16 * g as u64 + 4 * c as u64)), p[c] as f32 / 256., "corners, sampler {sampler}, fractions {a} {b}, channel {c}");
            }
        }
    }
    // The ramp as input 17 runs it: 2^12 places from texel 0's centre to texel 1's, 257 values, the weight moving every 16 places from the ninth.
    let (mut mem, srt) = scene(Format::R16, 2, 1, 64, |x, _, _| if x == 0 { 0 } else { 65535 });
    let u = uniforms(12, (1, 0), (2048, 2048), 1., tex_handle(0, 0, 0, 1));
    let ramp: Vec<u32> = (0..1u32 << 12)
        .map(|g| {
            run_srt(&k1, &u, [g, 0], &mut mem, srt);
            mem.read32(OUT + 4 * g as u64)
        })
        .collect();
    let changes: Vec<usize> = (1..ramp.len()).filter(|&g| ramp[g] != ramp[g - 1]).collect();
    assert_eq!((changes.len() + 1, &changes[..3]), (257, &[9, 24, 41][..]));
}

/// A kernel recorded thru the SSA layer samples as the hand-written one does: `ssa::sample`'s two copies into the staging pair and its one instruction, one channel a sample, each against the model at the same places; and a value live across a sample keeps its register.
#[cfg(feature = "ssa")]
#[test]
fn a_recorded_kernel_samples() {
    use valhall::ssa::{self, F};
    let four = |x: i64, y: i64| -> [u16; 4] { core::array::from_fn(|c| (x * 4099 + y * 257 + c as i64 * 9001 + 77) as u16) };
    let (mut mem, srt) = scene(Format::Rgba16, 8, 8, 64, |x, y, c| four(x as i64, y as i64)[c as usize]);
    // Places in 2^-12 of a texel, both axes with fractions, off the edges at both ends.
    let (step, start) = ((1365i64, 911i64), (-4096i64, -2000i64));
    ssa::begin();
    ssa::reserve(2);
    let g = ssa::gid();
    let (x, y) = (F::from_u32(g & ssa::U::splat(31)), F::from_u32(g >> 5));
    let s = x * (step.0 as f32 / 4096.) + start.0 as f32 / 4096.;
    let t = y * (step.1 as f32 / 4096.) + start.1 as f32 / 4096.;
    let red = ssa::sample(1, s, t, 0);
    let alpha = ssa::sample(1, s, t, 3);
    let green = ssa::sample(1, s, t, 1);
    ssa::store(0, 4, 0, red.to_bits());
    ssa::store(0, 4, 4, alpha.to_bits());
    // `red` and `s` are still wanted after two more samples have used the staging pair.
    ssa::store(0, 4, 8, (green + red).to_bits());
    ssa::store(0, 4, 12, s.to_bits());
    let comp = ssa::compile();
    assert_eq!(comp.kinds.iter().find(|k| k.0 == "sample").map(|k| k.1), Some(3), "{:?}", comp.kinds);
    let mut uniforms = vec![OUT, tex_handle(0, 0, 0, 1)];
    uniforms.extend_from_slice(&comp.consts);
    for g in 0..1u32 << 10 {
        run_srt(&comp.words, &uniforms, [g, 0], &mut mem, srt);
        let p = ((g & 31) as i64 * step.0 + start.0, (g >> 5) as i64 * step.1 + start.1);
        let m = tex::linear(tex::fixed(p.0, false), tex::fixed(p.1, false), (8, 8), Wrap::Edge, four);
        let at = OUT + 16 * g as u64;
        assert_eq!(mem.read32(at), m[0].to_bits(), "red at {g}");
        assert_eq!(mem.read32(at + 4), m[3].to_bits(), "alpha at {g}");
        assert_eq!(mem.read32(at + 8), (m[1] + m[0]).to_bits(), "green and red at {g}");
        assert_eq!(mem.read32(at + 12), (p.0 as f32 / 4096.).to_bits(), "s at {g}");
    }
}

/// A recorded kernel that takes all four channels in one sample, thru a handle it works out itself (`ssa::sample4`): two textures in one table, each invocation choosing its own by its place, every channel against the model, with values held across the sample still right after it.
#[test]
fn four_channels_thru_a_handle_from_a_value() {
    use valhall::ssa::{self, F, U};
    let four = |x: i64, y: i64| -> [u16; 4] { core::array::from_fn(|c| (x * 4099 + y * 257 + c as i64 * 9001 + 77) as u16) };
    // The second texture: the first's texels with the channels turned round, so a wrong handle shows in every channel.
    let turned = |x: i64, y: i64| -> [u16; 4] {
        let f = four(x, y);
        [f[3], f[0], f[1], f[2]]
    };
    let (mut mem, _) = scene(Format::Rgba16, 8, 8, 64, |x, y, c| four(x as i64, y as i64)[c as usize]);
    // The table's one entry again, its descriptors now three: the first texture, a sampler (linear, held at the edge), the second texture.
    let (texels, plane) = (TEXELS + 0x1000, PLANE + 0x100);
    put(&mut mem, TABLE, &tex::entry(DESCS, (tex::DESC * 3) as u64));
    put(&mut mem, DESCS + tex::DESC as u64, &SAMPLERS[0].words());
    put(&mut mem, DESCS + 2 * tex::DESC as u64, &Texture { format: Format::Rgba16, width: 8, height: 8, plane }.words());
    put(&mut mem, plane, &Plane { format: Format::Rgba16, width: 8, height: 8, row_bytes: 64, texels }.words());
    for y in 0..8i64 {
        for x in 0..8i64 {
            for (c, v) in turned(x, y).iter().enumerate() {
                let at = (texels - BASE) as usize + (y * 64 + x * 8) as usize + 2 * c;
                mem.bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    let srt = tex::srt(TABLE, 1);
    let (step, start) = ((1365i64, 911i64), (-4096i64, -2000i64));
    ssa::begin();
    ssa::reserve(1);
    let g = ssa::gid();
    let (x, y) = (F::from_u32(g & U::splat(31)), F::from_u32(g >> 5));
    let s = x * (step.0 as f32 / 4096.) + start.0 as f32 / 4096.;
    let t = y * (step.1 as f32 / 4096.) + start.1 as f32 / 4096.;
    // Odd rows read the second texture: the handle is a value, the two handles' difference added on those rows.
    let (h0, h1) = (tex_handle(0, 0, 0, 1) as u32, tex_handle(0, 2, 0, 1) as u32);
    let odd = (g >> 5) & U::splat(1);
    let handle = U::splat(h0) + odd.wrapping_mul(U::splat(h1.wrapping_sub(h0)));
    let kept = s * t;
    let c = ssa::sample4(handle, s, t);
    ssa::store(0, 5, 0, c[0].to_bits());
    ssa::store(0, 5, 4, c[1].to_bits());
    ssa::store(0, 5, 8, c[2].to_bits());
    ssa::store(0, 5, 12, c[3].to_bits());
    // `kept` was worked out before the sample and is wanted after it.
    ssa::store(0, 5, 16, kept.to_bits());
    ssa::store(0, 5, 20, (c[3] + c[0]).to_bits());
    let comp = ssa::compile();
    assert_eq!(comp.kinds.iter().find(|k| k.0 == "sample4").map(|k| k.1), Some(1), "{:?}", comp.kinds);
    let mut uniforms = vec![OUT];
    uniforms.extend_from_slice(&comp.consts);
    for g in 0..1u32 << 10 {
        run_srt(&comp.words, &uniforms, [g, 0], &mut mem, srt);
        let p = ((g & 31) as i64 * step.0 + start.0, (g >> 5) as i64 * step.1 + start.1);
        let (ps, pt) = (tex::fixed(p.0, false), tex::fixed(p.1, false));
        let m = if (g >> 5) & 1 == 1 { tex::linear(ps, pt, (8, 8), Wrap::Edge, turned) } else { tex::linear(ps, pt, (8, 8), Wrap::Edge, four) };
        let at = OUT + 32 * g as u64;
        for c in 0..4 {
            assert_eq!(mem.read32(at + 4 * c as u64), m[c].to_bits(), "channel {c} at {g}");
        }
        assert_eq!(mem.read32(at + 16), ((p.0 as f32 / 4096.) * (p.1 as f32 / 4096.)).to_bits(), "the value kept across the sample at {g}");
        assert_eq!(mem.read32(at + 20), (m[3] + m[0]).to_bits(), "alpha and red at {g}");
    }
}

/// The filter's weights are the Pro's: its sampler's values for gputest's gradient, counted on the device against the fractions' exact products (2026-12-10, forge 0e975426), are what this model gives counted the same way.
/// Linear with edge in texels: 11153 of 2^14 places apart, the most by 33257 of 2^24, the first at 388; linear with repeat in normalized coordinates: 15639, 34761, 1.
/// Rounding the far texel's weight to even at a half gives 34762 for the fifth; rounding each weight by itself or cutting any gives other counts.
#[test]
fn the_weights_are_the_pros() {
    let gradient = |x: i64, y: i64| (x * 40503 + y * 30011 + x * y * 977 + 12345) as u16;
    let texel = |x: i64, y: i64| [gradient(x, y), 0, 0, 65535];
    // What the device's run compared with: the four texels by the two fractions' products, exact, rounded once.
    let products = |fx: i64, fy: i64, wrap: Wrap| {
        let (fx, fy) = (fx - 128, fy - 128);
        let (x, y, a, b) = (fx >> 8, fy >> 8, (fx & 255) as u64, (fy & 255) as u64);
        let t = |i: i64, j: i64| gradient(wrap.texel(x + i, 64), wrap.texel(y + j, 64)) as u64;
        (((t(0, 0) * (256 - a) + t(1, 0) * a) * (256 - b) + (t(0, 1) * (256 - a) + t(1, 1) * a) * b) as f64 / (65536. * 65535.)) as f32
    };
    let (step, start) = ((2731i64, 2099i64), (-2 * 4096i64, -3000i64));
    for (wrap, pros) in [(Wrap::Edge, (11153, 33257, Some(388))), (Wrap::Repeat, (15639, 34761, Some(1)))] {
        let (mut differ, mut most, mut first) = (0u32, 0u32, None);
        for g in 0..1usize << 14 {
            let (fx, fy) = (tex::fixed((g & 127) as i64 * step.0 + start.0, false), tex::fixed((g >> 7) as i64 * step.1 + start.1, false));
            let (v, m) = (tex::linear(fx, fy, (64, 64), wrap, texel)[0], products(fx, fy, wrap));
            if v.to_bits() != m.to_bits() {
                differ += 1;
                first.get_or_insert(g);
            }
            most = most.max(((v - m).abs() * (1 << 24) as f32) as u32);
        }
        assert_eq!((differ, most, first), pros);
    }
}
