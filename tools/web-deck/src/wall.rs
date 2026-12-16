//! The person's wallpaper behind the deck: the `wallpaper` crate's picture of their wallpaper seed at the canvas's size, drawn here by its CPU rows.
//! - **What is the device's**: the picture (crates/wallpaper: the seed's candidates and their survey, the rows, the marks and the 4 x 4 refine), and its order (wallgen's: survey, first pass, marks, refine).
//! - **What is this file's**: where it runs. The device draws it once on the GPU thru valhall's Mali kernels and keeps it in the vault; a browser has neither yet, so the same source's CPU rows are drawn a few at a time between frames, and the deck shows each as it lands.
//! No browser here: the caller says when a step has run long enough (`more`), and takes the rows that changed.

use crate::pixel::Codes;
use core::ops::Range;
use wallpaper::Params;

/// The rows drawn between two looks at the clock.
const BAND: usize = 1 << 2;

enum Stage {
    /// The first pass, one sample a pixel, from this row down.
    First(usize),
    /// The refine of the marked pixels, from this row down.
    Refine(usize),
    Done,
}

pub struct Wall {
    p: Params,
    w: usize,
    h: usize,
    /// The picture as the crate draws it: working pixels, `w` x `h`.
    frame: Vec<u64>,
    /// The pixels the refine samples again, a bit each (wallpaper::mark_rows), made when the first pass ends.
    mask: Vec<u8>,
    /// The picture as the compose takes it: G2t16, a row empty (α 0) until it is drawn.
    pub out: Vec<u64>,
    stage: Stage,
}

impl Wall {
    /// The wallpaper of `seed` for a `w` x `h` canvas, nothing drawn yet: the seed's candidates are surveyed here (wallpaper::params), a sixteenth of the frame each.
    pub fn new(seed: &[u8; 32], w: usize, h: usize) -> Wall {
        Wall { p: wallpaper::params(seed, w, h), w, h, frame: vec![0; w * h], mask: Vec::new(), out: vec![0; w * h], stage: Stage::First(0) }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    pub fn done(&self) -> bool {
        matches!(self.stage, Stage::Done)
    }

    /// Draws while `more` says to (asked after every band): the rows that changed, to be sent to the GPU, empty when there is nothing left to draw.
    pub fn step(&mut self, codes: &Codes, mut more: impl FnMut() -> bool) -> Range<usize> {
        let (w, h) = (self.w, self.h);
        let from = match self.stage {
            Stage::First(y) | Stage::Refine(y) => y,
            Stage::Done => return 0..0,
        };
        let mut y = from;
        loop {
            // WHY: the last band is the rows left, which may be fewer than a band; drawn past `h` it would write past the frame.
            let end = if y + BAND < h { y + BAND } else { h };
            match self.stage {
                Stage::First(_) => wallpaper::render_rows(&self.p, y..end, &mut self.frame[y * w..end * w]),
                _ => {
                    let stride = wallpaper::mask_stride(w);
                    wallpaper::refine_rows(&self.p, y..end, &self.mask[y * stride..end * stride], &mut self.frame[y * w..end * w]);
                }
            }
            for i in y * w..end * w {
                self.out[i] = codes.opaque(self.frame[i]);
            }
            y = end;
            if y == h || !more() {
                break;
            }
        }
        self.stage = match self.stage {
            Stage::First(_) if y == h => {
                // The first pass is whole: the marks are read from it (integer compares, the whole frame at once as wallgen does), and the refine starts from the top.
                self.mask = vec![0; h * wallpaper::mask_stride(w)];
                wallpaper::mark_rows(&self.p, &self.frame, 0..h, &mut self.mask);
                Stage::Refine(0)
            }
            Stage::First(_) => Stage::First(y),
            _ if y == h => Stage::Done,
            _ => Stage::Refine(y),
        };
        from..y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_whole_in_steps() {
        let codes = Codes::new();
        let mut wall = Wall::new(&wallpaper::seed_of(7), 96, 208);
        let mut steps = 0;
        while !wall.done() {
            // Two bands a step.
            let mut left = 1;
            let rows = wall.step(&codes, || {
                left -= 1;
                left >= 0
            });
            assert!(!rows.is_empty());
            steps += 1;
        }
        assert!(steps > 2);
        // Every pixel opaque, and the picture not one flat colour.
        assert!(wall.out.iter().all(|&p| p >> 48 == 0xFFFF));
        assert!(wall.out.iter().any(|&p| p != wall.out[0]));
        assert!(wall.step(&codes, || true).is_empty());
    }
}
