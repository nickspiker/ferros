//! A circle's not-loaded look (owner, 2026-12-12: "a 50% blend on 25% grey (two stops under white) and a completely desaturated appearance until they load").
//! What a circle shows of a kist that is known but not ready on this device: its icon with no colour, mixed half and half with a grey two stops under white.
//! The loading pie (pie.rs) sweeps over it: where a channel's sweep has passed the icon's own channel shows, where it has not this look does (`assemble`), so the pie itself brings the colour back and nothing fades at the end.
//!
//! The look, at a pixel whose icon has the linear VSF RGB light (L_r, L_g, L_b):
//! - its luminance Y = `photopic`(L), VSF's own function (vsf colour::convert `vsf_rgb_to_photopic_f32`: VSF RGB to the Stockman and Sharpe 10° cones, then CIE 170-2's V*₁₀ weights, white 1; R 0.2584, G 0.6346, B 0.1070), so the grey of a colour is as bright to the eye as the colour was;
//! - the look's light N = Y + `BLEND` · (`GREY` − Y), the same in every channel: half the icon's grey and half the grey of light 1/4.
//! The mix is of light (linear), where "50%" and "two stops" mean what they say.
//!
//! An icon's pixels are g2t codes (vsf colour.md "8-bit Pictures With Headroom"): a code c in [0, 1) is tanh of the gamma 2 value, so its light is atanh(c)² (`g2t_light`) and a light's code is tanh(√L) (`g2t_code`); light above diffuse white (1) is kept all the way.
//! `Tables` holds both curves sampled, for a pixel loop: no transcendental a pixel.
//!
//! In darkness space (fluor's pixels: α and premultiplied darkness D, front to back with `under`), with the icon's layer (α, D_c) and the look's layer (α, D^N), a channel whose sweep covers s_c of the pixel:
//! D'_c = D^N + s_c · (D_c − D^N), α unchanged.
//! That is the icon cut by its channel's sweep in front and the look `under` it, channel by channel: the swept icon fills s_c of the pixel and the look takes the room it leaves, the one operator, never a second blend.
//! At s_c = 1 it is the icon's channel to the bit, at 0 the look's; between, it moves one way only, and it is as smooth in the share as the sweep is (C∞, pie.rs `sweep`).
//! The display's canvas holds premultiplied light (α − D), where the same is G + s_c · (I_c − G) (`assemble`); `assemble_darkness` is the same on α and darkness, and the tests hold the two equal.
//! No I/O, no std.

/// The grey's light, relative to white: two stops under it (owner: "25% grey (two stops under white)").
pub const GREY: f32 = 1. / (1 << 2) as f32;
/// The grey's share of the look, the rest the icon's own grey (owner: "a 50% blend").
pub const BLEND: f32 = 1. / (1 << 1) as f32;

/// The look's light for an icon pixel of linear VSF RGB light `l`: its photopic luminance mixed with `GREY` by `BLEND`.
#[inline]
pub fn light(l: [f32; 3]) -> f32 {
    mixed(crate::photopic(l))
}

/// A luminance mixed with `GREY` by `BLEND`.
#[inline]
fn mixed(y: f32) -> f32 {
    y + BLEND * (GREY - y)
}

/// A g2t code's light (code in [0, 1), white's light 1): atanh(c)².
#[inline]
pub fn g2t_light(c: f32) -> f32 {
    let v = libm::atanhf(c);
    v * v
}

/// A light's g2t code: tanh(√L).
#[inline]
pub fn g2t_code(l: f32) -> f32 {
    libm::tanhf(libm::sqrtf(l))
}

/// The look's g2t code for an icon pixel of straight g2t codes `c` (each in [0, 1)), worked out whole: what `Tables` samples.
pub fn code(c: [f32; 3]) -> f32 {
    g2t_code(light(c.map(g2t_light)))
}

/// The curves' steps.
pub const STEPS: usize = 1 << 12;
/// A table's length: a sample at each step's two ends, and one more so the last step's far end has a neighbour (`Tables::fill`).
pub const TABLE: usize = STEPS + 2;
/// The highest 16-bit code as a g2t code: 65535 of 65536.
const TOP: f32 = 65535. / 65536.;

/// Both curves sampled, and VSF's photopic weights, for a pixel loop (`not_loaded`).
/// The slices are the caller's (`TABLE` long each), so a process with a small stack keeps them on its heap.
#[derive(Clone, Copy)]
pub struct Tables<'a> {
    /// A straight code's light: entry i is `g2t_light`(i / `STEPS` · `TOP`), the last two the top code's.
    light: &'a [f32],
    /// A light's root to its 16-bit code: entry i is 65536 · tanh(i / `STEPS` · `root_top`).
    code: &'a [f32],
    /// The largest root the look can have: atanh(`TOP`), the top code's gamma 2 value.
    root_top: f32,
    /// The photopic weight of each VSF primary (`photopic` of each alone): the function is linear, so the sum of the three weighted lights is `photopic` of the pixel.
    weight: [f32; 3],
}

impl<'a> Tables<'a> {
    /// The two tables filled and taken.
    /// Panics unless each is `TABLE` long: a wrong length is the caller's bug.
    pub fn fill(light: &'a mut [f32], code: &'a mut [f32]) -> Tables<'a> {
        assert!(light.len() == TABLE && code.len() == TABLE);
        let root_top = libm::atanhf(TOP);
        let q = 1. / STEPS as f32;
        for i in 0..=STEPS {
            light[i] = g2t_light(i as f32 * q * TOP);
            code[i] = 65536. * libm::tanhf(i as f32 * q * root_top);
        }
        // Past the last step: the top again, so a pixel exactly at the top (its fraction 0) reads a neighbour that is there.
        light[STEPS + 1] = light[STEPS];
        code[STEPS + 1] = code[STEPS];
        let weight = [crate::photopic([1., 0., 0.]), crate::photopic([0., 1., 0.]), crate::photopic([0., 0., 1.])];
        Tables { light, code, root_top, weight }
    }

    /// A table read at `x` steps, linear between its samples.
    #[inline(always)]
    fn at(t: &[f32], x: f32) -> f32 {
        let i = x as usize;
        t[i] + (t[i + 1] - t[i]) * (x - i as f32)
    }

    /// The look's 16-bit straight code for straight 16-bit g2t codes `c` (red, green, blue), each as a fraction of the top code (0 to 1).
    /// The reads stay inside the tables: a fraction is at most 1, so its step is at most `STEPS`; the weights are positive and sum to 1 but for f32 rounding, so the look's light is at most the larger of `GREY` and the top code's light and its root at most `root_top`, a step of at most `STEPS` again (rounding can put it a hair past, inside the entry kept for that).
    #[inline(always)]
    fn grey(&self, c: [f32; 3]) -> f32 {
        let l = c.map(|c| Self::at(self.light, c * STEPS as f32));
        let y = self.weight[0] * l[0] + self.weight[1] * l[1] + self.weight[2] * l[2];
        Self::at(self.code, libm::sqrtf(mixed(y)) * (STEPS as f32 / self.root_top))
    }

    /// A premultiplied light pixel of g2t codes (the display's canvas: R, G, B in bits 0-15, 16-31, 32-47, α in 48-63, each channel at most α) as its not-loaded look: every channel the look's code times α, α unchanged.
    /// A transparent pixel stays transparent.
    #[inline]
    pub fn not_loaded(&self, p: u64) -> u64 {
        let a = p >> 48;
        if a == 0 {
            return 0;
        }
        // Straight codes as fractions of the top: a premultiplied channel over its α.
        let k = 1. / a as f32;
        let g = self.grey([(p & 0xFFFF) as f32 * k, (p >> 16 & 0xFFFF) as f32 * k, (p >> 32 & 0xFFFF) as f32 * k]);
        // The code is at most 65535 (tanh of at most `root_top`), so the channel is at most α.
        let v = (g * a as f32 * (1. / 65536.) + 0.5) as u64;
        a << 48 | v | v << 16 | v << 32
    }

    /// The same on α and premultiplied darkness (fluor's pixels, 16 bits each, `D ≤ α`): the look's darkness, the same in every channel.
    #[inline]
    pub fn not_loaded_darkness(&self, alpha: u16, d: [u16; 3]) -> u16 {
        if alpha == 0 {
            return 0;
        }
        let a = alpha as f32;
        let k = 1. / a;
        let g = self.grey(d.map(|d| (a - d as f32) * k));
        (a - g * a * (1. / 65536.) + 0.5) as u16
    }
}

/// A premultiplied light pixel `icon` and its not-loaded look `look` (`Tables::not_loaded`, the same α) put together under the three sweeps' coverages `s` (red, green, blue, each 0 to 1): each channel the look's, moved toward the icon's by its sweep; α unchanged.
/// Exact at both ends: at s = 1 the channel is the icon's to the bit, at 0 the look's (the channels are integers under 2^16, which f32 holds, and so is their difference).
#[inline]
pub fn assemble(icon: u64, look: u64, s: [f32; 3]) -> u64 {
    // s is in [0, 1] (`sweep`'s bound), so a channel lies between the look's and the icon's, inside its 16 bits.
    let m = |sh: u32, k: f32| {
        let (i, g) = ((icon >> sh & 0xFFFF) as f32, (look >> sh & 0xFFFF) as f32);
        ((g + k * (i - g) + 0.5) as u64) << sh
    };
    (icon & 0xFFFF << 48) | m(0, s[0]) | m(16, s[1]) | m(32, s[2])
}

/// The same on premultiplied darkness: D' = D^N + s · (D − D^N) a channel, for the icon's darkness `d` and the look's `look` (`Tables::not_loaded_darkness`).
#[inline]
pub fn assemble_darkness(d: [u16; 3], look: u16, s: [f32; 3]) -> [u16; 3] {
    let n = look as f32;
    [0, 1, 2].map(|c| (n + s[c] * (d[c] as f32 - n) + 0.5) as u16)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::pie;
    use std::vec;
    use std::vec::Vec;

    fn tables() -> (Vec<f32>, Vec<f32>) {
        (vec![0f32; TABLE], vec![0f32; TABLE])
    }

    /// A canvas pixel from straight 16-bit codes and α, premultiplied as the display's chains are (rounded down, a channel never past α).
    fn px(c: [u64; 3], a: u64) -> u64 {
        let m = |v: u64| v * a / 65535;
        a << 48 | m(c[0]) | m(c[1]) << 16 | m(c[2]) << 32
    }

    /// Pixels across the range: black, white's code, the top code, primaries, mid colours, part transparent.
    fn pixels() -> Vec<u64> {
        let codes: [[u64; 3]; 9] = [[0, 0, 0], [49911, 49911, 49911], [65535, 65535, 65535], [65535, 0, 0], [0, 65535, 0], [0, 0, 65535], [40000, 12000, 300], [5, 30000, 61000], [20000, 20001, 19999]];
        let mut v = Vec::new();
        for c in codes {
            for a in [65535u64, 40000, 257, 1] {
                v.push(px(c, a));
            }
        }
        v
    }

    /// VSF's weights are a grey's own light: white is 1, and the three primaries' weights are positive and sum to it (what `Tables::grey`'s bound stands on).
    #[test]
    fn the_weights_are_positive_and_sum_to_white() {
        let w = [crate::photopic([1., 0., 0.]), crate::photopic([0., 1., 0.]), crate::photopic([0., 0., 1.])];
        std::println!("photopic weights {w:?}");
        assert!(w.iter().all(|&x| x > 0.));
        assert!((w[0] + w[1] + w[2] - 1.).abs() < 1e-5);
        assert!((crate::photopic([1., 1., 1.]) - 1.).abs() < 1e-5);
        assert!((w[0] - 0.2584).abs() < 1e-3 && (w[1] - 0.6346).abs() < 1e-3 && (w[2] - 0.1070).abs() < 1e-3);
    }

    /// The owner's numbers: the grey is two stops under white, the blend a half; white's look is 5/8 of white, black's 1/8, and a colour's is half its own luminance and half the grey.
    #[test]
    fn the_look_is_half_the_icons_grey_and_half_the_grey() {
        assert_eq!(GREY, 0.25);
        assert_eq!(libm::log2f(GREY), -2.);
        assert_eq!(BLEND, 0.5);
        assert!((light([1., 1., 1.]) - 0.625).abs() < 1e-5);
        assert_eq!(light([0., 0., 0.]), 0.125);
        for l in [[0.9, 0.1, 0.3], [0., 2.5, 0.], [0.02, 0.01, 0.6]] {
            let n = light(l);
            // The grey of the look, as a colour, has that luminance: the desaturated half is as bright as the colour was.
            assert!((crate::photopic([n, n, n]) - (0.5 * crate::photopic(l) + 0.125)).abs() < 1e-5, "{l:?}");
        }
    }

    /// The code and its light are each other's inverse, with white at tanh(1).
    #[test]
    fn g2t_round_trips() {
        assert!((g2t_code(1.) - libm::tanhf(1.)).abs() < 1e-7);
        for c in [0., 0.1, 0.5, 0.7616, 0.9, 0.99] {
            assert!((g2t_code(g2t_light(c)) - c).abs() < 1e-5, "{c}");
        }
    }

    /// The tables give what the whole working gives within a code and a half of 16 bits up to an 8-bit icon's top code (255 of 256, 3.28 stops above white: every texel the display is handed), and within a fiftieth of the range above it, where the code's light runs up without bound inside the tables' last steps and nothing an icon holds reaches.
    #[test]
    fn the_tables_match_the_whole_working() {
        let (mut l, mut c) = tables();
        let t = Tables::fill(&mut l, &mut c);
        let (mut worst, mut worst_top) = (0f32, 0f32);
        let mut k = 0u64;
        while k < 65536 {
            for p in [[k, k, k], [k, 0, 65535 - k], [65535, k, k / 2], [k / 3, k, 7]] {
                let got = (t.not_loaded(px(p, 65535)) & 0xFFFF) as f32;
                let want = code(p.map(|v| v as f32 * (1. / 65536.))) * 65536.;
                let off = (got - want).abs();
                if p.iter().all(|&v| v <= 255 << 8) {
                    worst = worst.max(off);
                    assert!(off <= 1.5, "{p:?}: {got} for {want}");
                } else {
                    worst_top = worst_top.max(off);
                    assert!(off <= 65536. / 50., "{p:?}: {got} for {want}");
                }
            }
            k += 37;
        }
        std::println!("tables against the whole working: worst {worst} of 65536 up to code 255 of 256, {worst_top} above");
    }

    /// The look is a grey with the pixel's own α, a channel never past α, and nothing where there is nothing.
    #[test]
    fn the_look_is_grey_and_keeps_alpha() {
        let (mut l, mut c) = tables();
        let t = Tables::fill(&mut l, &mut c);
        assert_eq!(t.not_loaded(0), 0);
        for p in pixels() {
            let n = t.not_loaded(p);
            let (r, g, b, a) = (n & 0xFFFF, n >> 16 & 0xFFFF, n >> 32 & 0xFFFF, n >> 48);
            assert_eq!(a, p >> 48);
            assert!(r == g && g == b, "{p:#x}");
            assert!(r <= a, "{p:#x}: {r} past α {a}");
        }
        // The top code in every channel reads the tables' last step and stays inside them.
        let top = t.not_loaded(px([65535; 3], 65535));
        assert!(top & 0xFFFF <= 65535);
    }

    /// Fully swept is the icon, to the bit; unswept is the look, to the bit.
    #[test]
    fn swept_is_the_icon_and_unswept_is_the_look() {
        let (mut l, mut c) = tables();
        let t = Tables::fill(&mut l, &mut c);
        for p in pixels() {
            let n = t.not_loaded(p);
            assert_eq!(assemble(p, n, [1.; 3]), p, "{p:#x}");
            assert_eq!(assemble(p, n, [0.; 3]), n, "{p:#x}");
            // One channel swept: that channel the icon's, the others the look's.
            let b = assemble(p, n, [0., 0., 1.]);
            assert_eq!(b >> 32 & 0xFFFF, p >> 32 & 0xFFFF);
            assert_eq!(b & 0xFFFF_FFFF, n & 0xFFFF_FFFF);
            assert_eq!(b >> 48, p >> 48);
        }
    }

    /// Thru a whole circle: with every share whole each pixel is the icon's, with every share 0 the look's, whatever the pixel's place (`cover` is exact at both ends).
    #[test]
    fn a_whole_circle_at_both_ends() {
        let (mut l, mut c) = tables();
        let t = Tables::fill(&mut l, &mut c);
        let p = px([40000, 12000, 300], 65535);
        let n = t.not_loaded(p);
        for y in -20..=20 {
            for x in -20..=20 {
                let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
                assert_eq!(assemble(p, n, pie::cover(u, v, pie::Shares::DONE.turns())), p);
                assert_eq!(assemble(p, n, pie::cover(u, v, pie::Shares::default().turns())), n);
            }
        }
    }

    /// As a share grows, every pixel's channel moves from the look's to the icon's one way only (a code of rounding allowed), and stays between the two.
    #[test]
    fn monotone_in_the_share() {
        let (mut l, mut c) = tables();
        let t = Tables::fill(&mut l, &mut c);
        for p in [px([60000, 3000, 30000], 65535), px([100, 50000, 20000], 65535), px([40000, 12000, 300], 30000)] {
            let n = t.not_loaded(p);
            for y in -9..=9 {
                for x in -9..=9 {
                    let (u, v) = (x as f32 * 1.3 + 0.5, y as f32 * 1.3 + 0.5);
                    let mut last = n;
                    for k in 0..=256 {
                        let share = k as f32 * (1. / 256.);
                        let q = assemble(p, n, pie::cover(u, v, [share; 3]));
                        for sh in [0, 16, 32] {
                            let (i, g, was, is) = ((p >> sh & 0xFFFF) as i64, (n >> sh & 0xFFFF) as i64, (last >> sh & 0xFFFF) as i64, (q >> sh & 0xFFFF) as i64);
                            assert!(is >= i.min(g) && is <= i.max(g), "outside at ({u}, {v}) share {share}");
                            // Toward the icon: up where the icon's channel is above the look's, down where it is below.
                            assert!((is - was) * (i - g).signum() >= -1, "back at ({u}, {v}) share {share}: {was} then {is} of {g} to {i}");
                        }
                        last = q;
                    }
                }
            }
        }
    }

    /// C¹ in the share at the ends and the middle: the jump in the first difference of a channel (before it is rounded to a code) shrinks with the step, as the sweep's own does; a kink would keep it.
    #[test]
    fn smooth_in_the_share() {
        let (i, g) = (60000f32, 21000f32);
        for y in -6..=6 {
            for x in -6..=6 {
                let (u, v) = (x as f32 + 0.5, y as f32 - 8.);
                let f = |t: f32| g + pie::cover(u, v, [t, 0., 0.])[0] * (i - g);
                let jump = |t0: f32, h: f32| ((f(t0 + h) - f(t0)) / h - (f(t0) - f(t0 - h)) / h).abs() / (i - g);
                for t0 in [1. / 1024., 0.5, 1. - 1. / 1024.] {
                    let (coarse, fine) = (jump(t0, 1. / 2048.), jump(t0, 1. / 16384.));
                    assert!(fine < coarse * 0.25 + 0.5, "kink at t {t0}, ({u}, {v}): {coarse} then {fine}");
                }
            }
        }
    }

    /// Light and darkness agree: the look and the assembled pixel are the same thing in both spaces.
    #[test]
    fn light_and_darkness_agree() {
        let (mut l, mut c) = tables();
        let t = Tables::fill(&mut l, &mut c);
        for p in pixels() {
            let a = (p >> 48) as u16;
            let d = [0, 16, 32].map(|sh| a - (p >> sh & 0xFFFF) as u16);
            let n = t.not_loaded(p);
            let nd = t.not_loaded_darkness(a, d);
            assert!(((n & 0xFFFF) as i32 - (a - nd) as i32).abs() <= 1, "{p:#x}");
            for s in [[0., 0., 0.], [1., 1., 1.], [0.5, 0.25, 0.75], [1., 0., 0.3]] {
                let q = assemble(p, n, s);
                let qd = assemble_darkness(d, nd, s);
                for c in 0..3 {
                    assert!(((q >> (16 * c) & 0xFFFF) as i32 - (a - qd[c]) as i32).abs() <= 2, "{p:#x} s {s:?} channel {c}");
                }
            }
        }
    }
}
