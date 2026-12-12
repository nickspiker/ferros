//! The develop kernel (src/lib.rs `develop_kernel`) in valhall's emulator against its law on the CPU: each light thru the folded magic as 16-bit g2t darkness, 65535 (1 - tanh(g)), g the light's square root, or with the display's tone (the display's op 102: white over peak r, the roll-off's gain k) g = atanh(√(r light)) / k, which the display shows at the light itself; a light at or past the display's peak the brightest.

use lumis_gpu::{develop, develop_kernel};
use valhall::sim::{run, Memory};

/// The screen's pixels developed from a frame whose region x holds red `reds[x]`, both greens `green` and blue `blue` (RGGB, one region a screen pixel), thru the magic `gain` / 65536 on the diagonal, with the tone `(r, k)` (k 0 none): each pixel's (red, green, blue) darkness.
fn develop(reds: &[u16], green: u16, blue: u16, gain: f32, (r, k): (f32, f32)) -> Vec<[u32; 3]> {
    let (w, h) = (reds.len(), 2usize);
    let (sw, sh) = (2 * w, 2 * h);
    let mut src = vec![0u16; sw * sh];
    for y in 0..h {
        for x in 0..w {
            src[(2 * y) * sw + 2 * x] = reds[x];
            src[(2 * y) * sw + 2 * x + 1] = green;
            src[(2 * y + 1) * sw + 2 * x] = green;
            src[(2 * y + 1) * sw + 2 * x + 1] = blue;
        }
    }
    let mut words = [0u32; develop::PLAN_WORDS];
    words[develop::W] = w as u32;
    words[develop::SCALE] = 0.5f32.to_bits();
    words[develop::EW] = sw as u32;
    words[develop::EH] = sh as u32;
    words[develop::AX] = 0;
    words[develop::AXS] = sw as u32;
    words[develop::AY] = 1;
    words[develop::AYS] = sh as u32;
    words[develop::MASK] = !1;
    words[develop::SRC_W] = sw as u32;
    words[develop::SRC_H_MASK] = u32::MAX;
    words[develop::CLIP] = 65535;
    let q = gain / 65536.;
    for c in 0..3 {
        words[develop::QM + 4 * c] = q.to_bits();
    }
    words[develop::PICKS..develop::PICKS + 8].copy_from_slice(&[0, 0, 1, 0, 0, 1, 1, 1]);
    words[develop::H] = h as u32;
    words[develop::TONE_R] = r.to_bits();
    words[develop::TONE_K] = k.to_bits();
    let base = 0x8000_0000u64;
    let (src_at, plan_at, dst_at) = (0usize, sw * sh * 2, sw * sh * 2 + develop::PLAN_WORDS * 4);
    let mut mem = Memory { base, bytes: vec![0u8; dst_at + w * h * 8] };
    for (i, v) in src.iter().enumerate() {
        mem.bytes[src_at + 2 * i..src_at + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in words.iter().enumerate() {
        mem.bytes[plan_at + 4 * i..plan_at + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    let kernel = develop_kernel(false);
    let pairs = w / 2 * h;
    let mut u = vec![0u64; develop::SLOT_COUNT as usize];
    u[develop::DST as usize] = base + dst_at as u64;
    u[develop::SRC as usize] = base + src_at as u64;
    u[develop::PLAN as usize] = base + plan_at as u64;
    u[develop::SIZE as usize] = (w / 2) as u64 | (pairs as u64) << 32;
    u.extend_from_slice(&kernel.consts);
    for id in 0..pairs as u32 {
        run(&kernel.words, &u, [id, 0], &mut mem);
    }
    (0..w).map(|x| {
        let p = u64::from_le_bytes(mem.bytes[dst_at + 8 * x..dst_at + 8 * x + 8].try_into().unwrap());
        [(p >> 32) as u32 & 0xFFFF, (p >> 16) as u32 & 0xFFFF, p as u32 & 0xFFFF]
    }).collect()
}

/// The law on the CPU: a light's darkness, with the tone `(r, k)` or without (k 0).
fn law(light: f64, (r, k): (f64, f64)) -> f64 {
    let g = if k == 0. {
        light.sqrt()
    } else {
        let s = (r * light).sqrt();
        if s >= 1. {
            return 0.;
        }
        s.atanh() / k
    };
    65535. * (1. - g.tanh())
}

/// Within the emulator's special function unit (an ulp or so of each step) of the law, every tone from deep shadow to the display's peak, with the tone and without; the greens and blue at their own lights.
#[test]
fn develops_each_light_by_the_law() {
    let reds = [16u16, 256, 1 << 12, 1 << 14, 1 << 15, 49152, 60000, 65000];
    let (green, blue, gain) = (1u16 << 13, 1u16 << 10, (1 << 2) as f32);
    let r = 1. / (1 << 4) as f32;
    for tone in [(0f32, 0f32), (r, (r as f64).sqrt().atanh() as f32), (2., 0.999f64.sqrt().atanh() as f32)] {
        let got = develop(&reds, green, blue, gain, tone);
        let t = (tone.0 as f64, tone.1 as f64);
        for (x, px) in got.iter().enumerate() {
            for (c, v) in [reds[x], green, blue].into_iter().enumerate() {
                let light = v as f64 * gain as f64 / 65536.;
                let want = law(light, t);
                assert!((px[c] as f64 - want).abs() <= 4., "tone {tone:?}, pixel {x} channel {c}: light {light}, got {}, want {want}", px[c]);
            }
        }
    }
}
