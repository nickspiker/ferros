//! A signing key as a person can tell it from another at a glance (owner, 2026-12-29, of a development kist beside its release: "signature words from our wordlist or something, picture fractal thing", then "show the words and the fractal representation").
//!
//! - [`words`]: six words of the voca list, the key's first bits written in the list's base. Two keys share all six by chance once in about 2^70.
//! - [`picture`]: a square of texels (red, green, blue, the 8-bit gamma 2 codes a page's colours are, VSF RGB), a Julia set inside a disc. The key picks the set, its turn and its colours.
//!
//! Neither is a proof: a signature is checked by the stower, against the whole key. These are so a person sees that two kists of one name are two makers' (or one maker's two keys), and that an update is from the same key as before.
#![no_std]

/// The words a key is shown as.
pub const WORDS: usize = 6;

/// A key's first bits as six words of the voca list (its full alphabet, A#3177 words), most significant first.
/// The number is the key's first nine bytes, big end first, less its top two and a bit bits: six digits of base 3177 hold 69.8 bits of the 72.
pub fn words(key: &[u8; 32]) -> [&'static str; WORDS] {
    let list = voca::FULL.alphabet();
    let base = list.len() as u128;
    let mut n = key[..9].iter().fold(0u128, |n, b| n << 8 | *b as u128);
    let mut out = [""; WORDS];
    for word in out.iter_mut().rev() {
        // voca's words are ASCII a to z, checked where its list is made: the conversion cannot fail.
        *word = core::str::from_utf8(list[(n % base) as usize]).unwrap();
        n /= base;
    }
    out
}

/// The most steps a point is followed for.
const STEPS: u32 = 1 << 7;
/// Where a point is taken as gone, squared: far enough out that the smooth count's logarithm is well past its start.
const FAR: f32 = (1 << 8) as f32;
/// The samples a texel's side is cut into: each texel is the mean of 2 by 2.
const FINE: usize = 2;

/// A key's 16 bits at `at`, as a share of a whole from 0 up to 1.
fn share(key: &[u8; 32], at: usize) -> f32 {
    (((key[at] as u32) << 8 | key[at + 1] as u32) as f32 + 0.5) / (1u32 << 16) as f32
}

/// The key's picture: `n` by `n` texels into `out` (3 bytes each, row by row from the top left), the Julia set of z² + c inside a disc that fills the square, `ground` outside it.
///
/// What the key picks, each from its own two bytes:
/// - c: a point on the main cardioid's edge, pushed out by a 64th to a 16th of its distance from the origin. Along that edge the sets go from the cauliflower thru every count of spiral arms to the dendrites near the cusp's far side, and just outside it they are never one filled blob.
/// - the turn of the whole picture;
/// - the three colours' phases along the count of steps, and how fast the colours go round.
///
/// A point's light is a cosine of the logarithm of its smooth step count in each colour, so neighbouring bands meet with no edge; a point that never leaves is dark.
/// The disc's edge is one texel of smooth ramp into the ground, mixed in light.
pub fn picture(key: &[u8; 32], n: usize, ground: [u8; 3], out: &mut [u8]) {
    use core::f32::consts::TAU;
    assert!(out.len() == n * n * 3, "the picture's room is not n by n texels");
    let theta = TAU * share(key, 0);
    // The cardioid's edge at theta, and the push outward.
    let (c0x, c0y) = (libm::cosf(theta) / 2. - libm::cosf(2. * theta) / 4., libm::sinf(theta) / 2. - libm::sinf(2. * theta) / 4.);
    let push = 1. + (1. + 3. * share(key, 2)) / (1 << 6) as f32;
    let (cx, cy) = (c0x * push, c0y * push);
    let turn = TAU * share(key, 4);
    let (tc, ts) = (libm::cosf(turn), libm::sinf(turn));
    let phase = [TAU * share(key, 6), TAU * share(key, 8), TAU * share(key, 10)];
    // The colours go round once in one to two doublings of the count: by the count's logarithm, so the many steps taken close to the set do not turn its rim into noise finer than a texel.
    let rate = TAU / (1. + share(key, 12));
    // The square spans the plane from -1.5 to 1.5: every such set lies inside radius 2, and its body inside 1.5.
    let half = n as f32 / 2.;
    let scale = 1.5 / half;
    let ground = ground.map(|c| (c as f32 / 256.) * (c as f32 / 256.));
    let fine = (n * FINE) as f32 / 2.;
    for y in 0..n {
        for x in 0..n {
            let mut light = [0f32; 3];
            for s in 0..FINE * FINE {
                // The sample's place from the square's middle, in texels.
                let (px, py) = ((x * FINE + s % FINE) as f32 + 0.5 - fine, (y * FINE + s / FINE) as f32 + 0.5 - fine);
                let (px, py) = (px / FINE as f32, py / FINE as f32);
                let (mut zx, mut zy) = ((px * tc - py * ts) * scale, (px * ts + py * tc) * scale);
                let mut steps = 0;
                let mut r2 = zx * zx + zy * zy;
                while steps < STEPS && r2 < FAR {
                    (zx, zy) = (zx * zx - zy * zy + cx, 2. * zx * zy + cy);
                    r2 = zx * zx + zy * zy;
                    steps += 1;
                }
                // Gone: the smooth count, which takes off the part of a step the point overshot by. Never gone: dark.
                let own = if r2 >= FAR {
                    let count = steps as f32 + 1. - libm::log2f(libm::log2f(r2) / 2.);
                    phase.map(|p| 0.5 + 0.5 * libm::cosf(libm::log2f(1. + count) * rate + p))
                } else {
                    [0.; 3]
                };
                // Inside the disc the set, outside the ground, a texel of smooth ramp between: 0 at half a texel inside the rim, 1 at half a texel outside.
                let d = libm::sqrtf(px * px + py * py) - half + 1.;
                let t = if d <= 0. { 0. } else if d >= 1. { 1. } else { d * d * (3. - 2. * d) };
                for ch in 0..3 {
                    light[ch] += own[ch] * (1. - t) + ground[ch] * t;
                }
            }
            for ch in 0..3 {
                // The gamma 2 code of the mean light, floored: the light is 0 to 1, so the code is 0 to 255 but for light of exactly 1, whose 256 the cast holds at 255.
                out[(y * n + x) * 3 + ch] = (libm::sqrtf(light[ch] / (FINE * FINE) as f32) * 256.) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    #[test]
    fn words_are_the_key_s_first_bits() {
        let mut key = [0u8; 32];
        let list = voca::FULL.alphabet();
        let word = |i: usize| core::str::from_utf8(list[i]).unwrap();
        assert_eq!(words(&key), [word(0); WORDS]);
        // The ninth byte is the least digit's: one more there is the next word last.
        key[8] = 1;
        assert_eq!(words(&key)[WORDS - 1], word(1));
        assert_eq!(words(&key)[..WORDS - 1], [word(0); WORDS - 1]);
        // Bytes past the ninth change nothing.
        key[9] = 255;
        assert_eq!(words(&key)[WORDS - 1], word(1));
        // Another key, other words.
        let other: [u8; 32] = core::array::from_fn(|i| (i * 37 + 11) as u8);
        assert_ne!(words(&other), words(&key));
    }

    #[test]
    fn a_picture_is_the_key_s_and_fills_its_disc() {
        let n = 64;
        let a: [u8; 32] = core::array::from_fn(|i| (i * 37 + 11) as u8);
        let b: [u8; 32] = core::array::from_fn(|i| (i * 91 + 3) as u8);
        let ground = [40, 50, 60];
        let (mut pa, mut pb, mut again) = (vec![0u8; n * n * 3], vec![0u8; n * n * 3], vec![0u8; n * n * 3]);
        picture(&a, n, ground, &mut pa);
        picture(&b, n, ground, &mut pb);
        picture(&a, n, ground, &mut again);
        assert_eq!(pa, again);
        assert_ne!(pa, pb);
        // The corners are the ground, to its own codes within the floor's one.
        for ch in 0..3 {
            assert!((pa[ch] as i32 - ground[ch] as i32).abs() <= 1, "corner {} against ground {}", pa[ch], ground[ch]);
        }
        // Inside the disc the picture is not one flat colour: some channel spans half its range or more.
        let inside: vec::Vec<usize> = (0..n * n).filter(|i| { let (x, y) = ((i % n) as f32 - 31.5, (i / n) as f32 - 31.5); x * x + y * y < 28. * 28. }).collect();
        assert!((0..3).any(|ch| { let v = inside.iter().map(|i| pa[i * 3 + ch]); v.clone().max().unwrap() - v.min().unwrap() >= 128 }));
    }
}
