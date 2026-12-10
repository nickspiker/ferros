//! The update's screen (the owner, 2026-12-09, of the amber line the kernel wrote over the glass while an approved update was written: "can we keep the attest screen but nix the keyboard and the blinkie/words and put a progress bar and centered text below it showing what the old amber and black terminal text did?"): what the attest screen draws from the kernel's numbers while the write runs, the parts of it that are plain functions, tested on the host.
//!
//! - **The numbers** (`Progress`): the kernel's record of the write (its update.rs `progress`, SYS_UNLOCK op 33), pushed by the update's bell at each move.
//! - **The fraction** (`Progress::fraction`): one bar for the whole write, from the counts alone, so it only grows, and it stands where it stopped when a write is refused.
//!   The weights are sixteenths, from the log of a real update on the Pro (2026-12-09: 54 programs kept in A#239 ms, the boot image's A#16384 blocks written in A#116 ms, read back in A#140 ms): the programs 7, the write 4, the read back 4, and 1 for the set, the record and the switch, which is said only by the write's end.
//! - **The bar** (`Bar`): its place and size from the screen's width as the attest screen sizes its other parts, its shape and its fill's edge as smooth functions of the pixel's place and of the fraction (AGENT.md "GUI Continuity"), and each pixel composed front to back (the fill, the track under it, the background under both).

/// The write's steps, the record's first byte (the kernel's update.rs `P_*`).
pub const NONE: u8 = 0;
pub const PROGRAMS: u8 = 1;
pub const WRITE: u8 = 2;
pub const READ: u8 = 3;
pub const SWITCH: u8 = 4;
pub const WRITTEN: u8 = 5;
pub const REFUSED: u8 = 6;

/// The record's length: the step, then five counts of eight bytes.
pub const RECORD: usize = 1 + 5 * 8;

/// The weights, in sixteenths (module docs).
const W_PROGRAMS: f32 = 7.;
const W_WRITE: f32 = 4.;
const W_READ: f32 = 4.;
const W_SWITCH: f32 = 1.;
const W_ALL: f32 = (1 << 4) as f32;

/// What the write has done so far.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Progress {
    pub step: u8,
    /// The programs kept, and how many the release carries.
    pub kept: u64,
    pub programs: u64,
    /// The boot image's blocks written, read back, and in all.
    pub written: u64,
    pub read: u64,
    pub blocks: u64,
}

impl Progress {
    /// The kernel's record read.
    pub fn read(b: &[u8; RECORD]) -> Progress {
        let n = |k: usize| u64::from_le_bytes(b[1 + 8 * k..9 + 8 * k].try_into().unwrap());
        Progress { step: b[0], kept: n(0), programs: n(1), written: n(2), read: n(3), blocks: n(4) }
    }

    /// A write is under way or has ended: there is something to draw.
    pub fn any(&self) -> bool {
        self.step != NONE
    }

    /// The write has ended, written or refused: nothing more comes.
    pub fn ended(&self) -> bool {
        self.step == WRITTEN || self.step == REFUSED
    }

    /// The share of the whole write done, 0 to 1 (module docs): from the counts, each of which only grows, so the bar never steps back, and a refused write's bar stands where it stopped.
    pub fn fraction(&self) -> f32 {
        // WHY the zero tests: the counts are the kernel's record, read from outside this code. A release may carry no program to keep (then they are all kept), and a record from before any approve has no blocks (then none is written).
        // PROOF they are needed: without them the share is 0 / 0, a NaN, and every pixel of the bar drawn from it is NaN's cast, black.
        let programs = if self.programs == 0 { 1. } else { self.kept as f32 / self.programs as f32 };
        let (written, read) = if self.blocks == 0 { (0., 0.) } else { (self.written as f32 / self.blocks as f32, self.read as f32 / self.blocks as f32) };
        let switched = (self.step == WRITTEN) as u8 as f32;
        (W_PROGRAMS * programs + W_WRITE * written + W_READ * read + W_SWITCH * switched) / W_ALL
    }
}

/// How sharp the bar's outline is: its coverage runs ½(1 − tanh(SHARP · d)) across the distance d from the outline, in pixels, which is the width a pixel's own area gives a straight edge.
const SHARP: f32 = (1 << 1) as f32;

/// The progress bar on the attest screen: a track the width of the screen's wide button, its ends a superellipse of power 3 (the buttons' corners), and a fill that grows from the left.
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    /// The track's left and right ends.
    pub x0: f32,
    pub x1: f32,
    /// The row its middle lies on.
    pub cy: f32,
    /// Half its height, the radius of its ends.
    pub half: f32,
}

impl Bar {
    /// The bar for a screen `w` pixels wide, its middle on row `cy`, at the scale's factor `k` (the attest screen's text and buttons follow it): a sixteenth of the width in from each side, as the wide button is, and 2⁻⁶ of the width high, the unit the mark's place is given in.
    pub fn new(w: f32, cy: f32, k: f32) -> Bar {
        Bar { x0: w * (1. / (1 << 4) as f32), x1: w - w * (1. / (1 << 4) as f32), cy, half: w * k * (1. / (1 << 7) as f32) }
    }

    /// The rows the bar touches, first and one past the last: its height and the outline's ramp on each side, 4 pixels, past which the coverage is under a 2⁻¹⁴ of a pixel, the surface's own step (½(1 − tanh(8)) is 6 · 10⁻⁸).
    pub fn rows(&self) -> (usize, usize) {
        ((self.cy - self.half - 4.) as usize, (self.cy + self.half + 5.) as usize)
    }

    /// How much of the pixel centred at (`x`, `y`) the track covers, 0 to 1.
    /// The outline is the 3-norm's: n = ∛(q³ + |v|³) = `half`, with v the height off the middle row and q how far the point lies past the straight part toward an end, 0 along it.
    /// q is a floor at 0 (a `max`), and what draws is q³, whose first two derivatives are 0 where the floor begins, so the coverage has no kink there; |v|³ the same at the middle row.
    /// n itself has a kink on the axis of the straight part (there n = |v|), which the coverage does not show: at SHARP · half from the outline the tanh is within the surface's step of 1 (half is 4 pixels or more on a panel 1024 wide or wider at the scale's least, a half, and both boards' panels are wider; tanh(8) is 1 − 2 · 10⁻⁷). On a narrower panel the kink would be there at the size of what the tanh still lacks of 1.
    pub fn shape(&self, x: f32, y: f32) -> f32 {
        let mid = (self.x0 + self.x1) * 0.5;
        let straight = (self.x1 - self.x0) * 0.5 - self.half;
        let u = libm::fabsf(x - mid) - straight;
        let q = (u + libm::fabsf(u)) * 0.5;
        let v = libm::fabsf(y - self.cy);
        let n = libm::cbrtf(q * q * q + v * v * v);
        0.5 - 0.5 * libm::tanhf(SHARP * (n - self.half))
    }

    /// Where the fill's edge stands at fraction `f`: from an end's radius before the track's left end to one past its right, so at 0 nothing of the track is filled and at 1 all of it is (`fill`'s tanh is within 2⁻¹¹ of its end there).
    pub fn edge(&self, f: f32) -> f32 {
        self.x0 - self.half + f * (self.x1 - self.x0 + 2. * self.half)
    }

    /// How much of the column at `x` the fill covers at fraction `f`, 0 to 1: ½(1 − tanh((x − edge) / s)), s a quarter of the end's radius. Smooth in x and in f at every value of both, so the fill's edge has no step as it moves, begins from nothing and ends whole.
    pub fn fill(&self, x: f32, f: f32) -> f32 {
        0.5 - 0.5 * libm::tanhf((x - self.edge(f)) * 4. / self.half)
    }

    /// The pixel at column `x`, row `y` at fraction `f`, as one grey of the attest screen's working values (gamma 2: light is the value's square), over the background grey `bg`.
    /// Front to back, in light: the fill (grey `fill`) into an empty accumulator at α = the track's coverage times the fill's, the track (grey `track`) under it in the room that α leaves, the background under both in the room left then.
    pub fn pixel(&self, x: usize, y: usize, f: f32, fill: u64, track: u64, bg: u64) -> u64 {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let s = self.shape(px, py);
        let mut acc = (0f32, 0f32);
        under(&mut acc, fill, s * self.fill(px, f));
        under(&mut acc, track, s);
        under(&mut acc, bg, 1.);
        libm::sqrtf(acc.0) as u64
    }
}

/// A layer of grey `v` (gamma 2) at opacity `a` under what `acc` (light, α) already holds: it takes the room the α leaves, and light and α each grow by its share.
fn under(acc: &mut (f32, f32), v: u64, a: f32) {
    let room = 1. - acc.1;
    acc.0 += (v * v) as f32 * a * room;
    acc.1 += a * room;
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn rec(p: &Progress) -> [u8; RECORD] {
        let mut b = [0u8; RECORD];
        b[0] = p.step;
        for (k, n) in [p.kept, p.programs, p.written, p.read, p.blocks].iter().enumerate() {
            b[1 + 8 * k..9 + 8 * k].copy_from_slice(&n.to_le_bytes());
        }
        b
    }

    /// A whole write as the kernel tells it: the programs one at a time, the image a run of 256 blocks at a time, written then read back, the switch, the end.
    fn a_write(programs: u64, blocks: u64) -> Vec<Progress> {
        let mut p = Progress { step: PROGRAMS, kept: 0, programs, written: 0, read: 0, blocks };
        let mut all = std::vec![p];
        for k in 1..=programs {
            p.kept = k;
            all.push(p);
        }
        p.step = WRITE;
        for k in (256..=blocks).step_by(256) {
            p.written = k;
            all.push(p);
        }
        p.step = READ;
        for k in (256..=blocks).step_by(256) {
            p.read = k;
            all.push(p);
        }
        p.step = SWITCH;
        all.push(p);
        p.step = WRITTEN;
        all.push(p);
        all
    }

    #[test]
    fn the_record_reads_back() {
        let p = Progress { step: READ, kept: 54, programs: 54, written: 16384, read: 512, blocks: 16384 };
        assert_eq!(Progress::read(&rec(&p)), p);
        assert!(p.any() && !p.ended());
        assert!(!Progress::read(&[0; RECORD]).any());
    }

    #[test]
    fn the_fraction_only_grows_and_ends_whole() {
        for (programs, blocks) in [(54, 16384), (22, 16384), (0, 16384), (1, 256)] {
            let w = a_write(programs, blocks);
            let f: Vec<f32> = w.iter().map(Progress::fraction).collect();
            assert!(f.windows(2).all(|p| p[1] >= p[0]), "{programs} programs: the bar stepped back");
            assert_eq!(*f.last().unwrap(), 1.);
            assert!(w.last().unwrap().ended());
            // Nothing kept yet: nothing done, unless there is nothing to keep.
            assert_eq!(f[0], if programs == 0 { 7. / 16. } else { 0. });
        }
    }

    #[test]
    fn the_weights_are_the_measured_shares() {
        let p = |step, kept, written, read| Progress { step, kept, programs: 54, written, read, blocks: 16384 }.fraction();
        assert_eq!(p(PROGRAMS, 27, 0, 0), 3.5 / 16.);
        assert_eq!(p(WRITE, 54, 0, 0), 7. / 16.);
        assert_eq!(p(WRITE, 54, 8192, 0), 9. / 16.);
        assert_eq!(p(READ, 54, 16384, 0), 11. / 16.);
        assert_eq!(p(SWITCH, 54, 16384, 16384), 15. / 16.);
        assert_eq!(p(WRITTEN, 54, 16384, 16384), 1.);
    }

    #[test]
    fn a_refused_write_stands_where_it_stopped() {
        let at = Progress { step: WRITE, kept: 54, programs: 54, written: 4096, read: 0, blocks: 16384 };
        let refused = Progress { step: REFUSED, ..at };
        assert_eq!(refused.fraction(), at.fraction());
        assert!(refused.ended());
    }

    #[test]
    fn a_record_of_nothing_is_no_nan() {
        // Before any approve: no programs named, no blocks.
        let f = Progress { step: NONE, kept: 0, programs: 0, written: 0, read: 0, blocks: 0 }.fraction();
        assert!(f.is_finite());
    }

    /// The Pro's screen (1344 wide) and the 8a's (1080) at scale one, and the narrowest the claims are held to, at the scale's least.
    fn bars() -> [Bar; 3] {
        [Bar::new(1344., 1100., 1.), Bar::new(1080., 900., 1.), Bar::new(1024., 800., 0.5)]
    }

    #[test]
    fn the_bar_is_sized_from_the_width() {
        let b = Bar::new(1344., 1100., 1.);
        assert_eq!((b.x0, b.x1, b.half), (84., 1260., 10.5));
        // Twice the scale, twice the height, the same width.
        let big = Bar::new(1344., 1100., 2.);
        assert_eq!((big.x0, big.x1, big.half), (84., 1260., 21.));
        let (y0, y1) = b.rows();
        assert!(y0 as f32 <= b.cy - b.half - 4. && y1 as f32 >= b.cy + b.half + 4.);
    }

    #[test]
    fn the_shape_is_whole_inside_and_nothing_outside() {
        for b in bars() {
            let mid = (b.x0 + b.x1) * 0.5;
            // On the axis, along the straight part and at the ends' centres: whole to the surface's step.
            for x in [b.x0 + b.half, mid, b.x1 - b.half] {
                assert!(b.shape(x, b.cy) > 1. - 1. / 16384.);
            }
            // On the outline: half covered, at the top, the bottom and both ends.
            for (x, y) in [(mid, b.cy - b.half), (mid, b.cy + b.half), (b.x0, b.cy), (b.x1, b.cy)] {
                assert!((b.shape(x, y) - 0.5).abs() < 1e-3, "{:?}", (x, y));
            }
            // Past the rows it says it touches: under the surface's step.
            let (y0, y1) = b.rows();
            assert!(b.shape(mid, y0 as f32) < 1. / 16384. && b.shape(mid, y1 as f32) < 1. / 16384.);
            assert!(b.shape(b.x0 - 4., b.cy) < 1. / 16384. && b.shape(b.x1 + 4., b.cy) < 1. / 16384.);
        }
    }

    /// The largest step of `g` over [a, b] walked in `n` equal steps, and the largest change of that step from one to the next: a function with a jump shows the first not shrinking as n grows, one with a kink the second.
    fn steps(g: impl Fn(f32) -> f32, a: f32, b: f32, n: usize) -> (f32, f32) {
        let v: Vec<f32> = (0..=n).map(|k| g(a + (b - a) * k as f32 / n as f32)).collect();
        let d: Vec<f32> = v.windows(2).map(|p| p[1] - p[0]).collect();
        let jump = d.iter().fold(0f32, |m, x| m.max(x.abs()));
        let kink = d.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0f32, f32::max);
        (jump, kink)
    }

    #[test]
    fn the_shape_has_no_jump_and_no_kink() {
        for b in bars() {
            let mid = (b.x0 + b.x1) * 0.5;
            // Along rows thru the outline (the middle row, and one a third of the radius off it) and down columns (thru the straight part, where an end begins, and thru an end): at 64 samples a pixel the step is a 64th of the slope and its change a 64th of that.
            let n = |len: f32| (len * 64.) as usize;
            let lines: [(&str, &dyn Fn(f32) -> f32, f32, f32); 5] = [
                ("the middle row", &|x| b.shape(x, b.cy), b.x0 - 8., b.x1 + 8.),
                ("a row off the middle", &|x| b.shape(x, b.cy + b.half / 3.), b.x0 - 8., b.x1 + 8.),
                ("a column of the straight part", &|y| b.shape(mid, y), b.cy - b.half - 8., b.cy + b.half + 8.),
                ("the column where an end begins", &|y| b.shape(b.x0 + b.half, y), b.cy - b.half - 8., b.cy + b.half + 8.),
                ("a column thru an end", &|y| b.shape(b.x0 + b.half / 2., y), b.cy - b.half - 8., b.cy + b.half + 8.),
            ];
            for (what, g, a, z) in lines {
                let (jump, kink) = steps(g, a, z, n(z - a));
                // The steepest the coverage runs is SHARP / 2 a pixel (tanh's slope at 0, halved), so a 64th of that a step; its slope changes by at most SHARP² · 0.77 / 2 a pixel a pixel, a 64th of a 64th of that a step. Twice each as the bound: a jump or a kink would be whole orders above.
                assert!(jump < 2. * SHARP / 2. / 64., "{what}: a jump of {jump}");
                assert!(kink < 2. * SHARP * SHARP / 64. / 64., "{what}: a kink of {kink}");
            }
        }
    }

    #[test]
    fn the_fill_begins_from_nothing_and_ends_whole() {
        for b in bars() {
            // Empty: nothing of the track filled, at its left end and beyond.
            assert!(b.fill(b.x0, 0.) < 1. / 2048.);
            assert!(b.fill(b.x1, 0.) == 0.);
            // Whole: all of it, to its right end.
            assert!(b.fill(b.x1, 1.) > 1. - 1. / 2048.);
            assert!(b.fill(b.x0, 1.) == 1.);
            // Half way, the edge is on the track's middle.
            assert!((b.fill((b.x0 + b.x1) * 0.5, 0.5) - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn the_fill_has_no_jump_and_no_kink_in_place_or_in_fraction() {
        for b in bars() {
            let len = b.x1 - b.x0 + 16.;
            let n = (len * 64.) as usize;
            // Its steepest is 2 / half a pixel (tanh's slope at 0 over s = half / 4, halved).
            let slope = 2. / b.half;
            for f in [0., 0.25, 0.5, 1.] {
                let (jump, kink) = steps(|x| b.fill(x, f), b.x0 - 8., b.x1 + 8., n);
                assert!(jump < 2. * slope / 64., "fraction {f}: a jump of {jump} along the bar");
                assert!(kink < 2. * slope * slope * 4. / 64. / 64., "fraction {f}: a kink of {kink} along the bar");
            }
            // In the fraction, thru both ends of its range (the ends are the test: the fill starts and lands with no step), at a pixel near each end and the middle: f moves the edge by the bar's whole length and two radii.
            let travel = b.x1 - b.x0 + 2. * b.half;
            let m = 1 << 14;
            for x in [b.x0 + 1., (b.x0 + b.x1) * 0.5, b.x1 - 1.] {
                let (jump, kink) = steps(|f| b.fill(x, f), -0.125, 1.125, m);
                let per = slope * travel * 1.25 / m as f32;
                assert!(jump < 2. * per, "column {x}: a jump of {jump} as the fraction moves");
                assert!(kink < 2. * per * per * 4. + 1e-6, "column {x}: a kink of {kink} as the fraction moves");
            }
        }
    }

    #[test]
    fn a_pixel_is_the_fill_the_track_or_the_background() {
        let b = Bar::new(1344., 1100., 1.);
        let (fill, track, bg) = (9000, 2600, 0);
        let row = b.cy as usize;
        // Half done: filled on the left, the track on the right, the background above.
        // To the root's last unit: the value is the light's root, cut to a whole number.
        assert!(fill - b.pixel(200, row, 0.5, fill, track, bg) <= 1);
        assert!(track - b.pixel(1100, row, 0.5, fill, track, bg) <= 1);
        assert_eq!(b.pixel(200, row - 40, 0.5, fill, track, bg), 0);
        // Over the bound screen's green the background's own value comes back outside the bar.
        assert!(16384 - b.pixel(200, row - 40, 0.5, fill, track, 16384) <= 1);
        // At the edge: between the two.
        let e = b.edge(0.5) as usize;
        let p = b.pixel(e, row, 0.5, fill, track, bg);
        assert!(p > track && p < fill);
    }

    /// The update's screen below the mark, rendered for a look on the host: the bar at a fraction and the line under it, as greys (8 bits, gamma 2) in a raw file the caller turns into a picture.
    /// Only when AHAU_UPDATE_DUMP names a directory: `AHAU_UPDATE_DUMP=target/update-screen cargo test -p ahau_core dump`.
    #[test]
    fn dump() {
        let Ok(dir) = std::env::var("AHAU_UPDATE_DUMP") else { return };
        let (w, h) = (1344usize, 400usize);
        let b = Bar::new(w as f32, 120., 1.);
        let px = (w / 34) as f32;
        let mut glyphs = ferros_glyphs::Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).unwrap();
        let shots: [(&str, Progress, &str); 4] = [
            ("programs", Progress { step: PROGRAMS, kept: 12, programs: 22, written: 0, read: 0, blocks: 16384 }, "updating ferros: its programs 12 of 22"),
            ("write", Progress { step: WRITE, kept: 22, programs: 22, written: 8192, read: 0, blocks: 16384 }, "updating ferros: writing the boot slot"),
            ("read", Progress { step: READ, kept: 22, programs: 22, written: 16384, read: 12288, blocks: 16384 }, "updating ferros: reading it back"),
            ("written", Progress { step: WRITTEN, kept: 22, programs: 22, written: 16384, read: 16384, blocks: 16384 }, "updating ferros: written; restart to start it"),
        ];
        for (name, p, words) in shots {
            let mut s = std::vec![0u64; w * h];
            let (y0, y1) = b.rows();
            for y in y0..y1 {
                for x in 0..w {
                    s[y * w + x] = b.pixel(x, y, p.fraction(), 9000, 2600, 0);
                }
            }
            // The line as the status draws it: centred, a line's pitch and a half under the bar, in the quiet grey.
            let tw = glyphs.width(words, px);
            let base = b.cy + b.half + px * 2.;
            glyphs.cover(words, (w as f32 - tw) * 0.5, base, px, (1., 0.), |x, y, a| {
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    let v = 7000f32 * libm::sqrtf(a as f32 / 65535.);
                    let i = y as usize * w + x as usize;
                    s[i] = s[i].max(v as u64);
                }
            });
            let bytes: Vec<u8> = s.iter().map(|&v| (v >> 6).min(255) as u8).collect();
            std::fs::write(std::format!("{dir}/update-{name}.gray"), bytes).unwrap();
        }
        std::println!("{w} {h}");
    }
}
