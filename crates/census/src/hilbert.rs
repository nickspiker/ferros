//! The Hilbert curve the RAM's frames are laid on (owner, 2026-12-09: "Hilbert is fine and build it how you want").
//!
//! One step of the curve is one cell, and steps next to each other on the curve are next to each other on the screen, so a run of frames one process holds is a blob and never a thin strip.
//! The curve nests: the cell a step of a finer curve lies in is the step of the coarser curve its high bits name (`xy(k + j, d) >> j == xy(k, d >> 2j)`, tested), so the owner map (a cell a frame) and the content image (a frame many pixels) drawn at different orders overlay exactly.
//! The orientation: it starts in the top left corner, runs across the top half first and ends in the bottom left corner, so a square half filled is its top half, and a second square stacked under the first starts right under where the first ended (`Layout`).

/// Where step `d` of the curve of order `order` lies: (x across, y down), each below 2^order.
/// The classic walk from the low digit up, each digit a quadrant, with its two reflections done by bit masks instead of branches (a reflection of a value below s is its XOR with s - 1; the swap is an XOR thru a mask).
pub fn xy(order: u32, d: u64) -> (u32, u32) {
    let (mut x, mut y, mut t) = (0u32, 0u32, d);
    for k in 0..order {
        let s = 1u32 << k;
        let rx = (t >> 1) as u32 & 1;
        let ry = (t as u32 ^ rx) & 1;
        // Quadrant 3 (rx 1, ry 0) is reflected thru its centre, quadrants 0 and 3 (ry 0) transposed.
        let flip = (s - 1) & (rx & (ry ^ 1)).wrapping_neg();
        x ^= flip;
        y ^= flip;
        let swap = (x ^ y) & (ry ^ 1).wrapping_neg();
        x ^= swap;
        y ^= swap;
        x += s * rx;
        y += s * ry;
        t >>= 2;
    }
    // Transposed: the classic curve runs up its left half first, this one across its top half.
    (y, x)
}

/// The step of the curve of order `order` that lies at (x, y): `xy`'s inverse.
pub fn step(order: u32, x: u32, y: u32) -> u64 {
    let (mut x, mut y) = (y, x);
    let mut d = 0u64;
    for k in (0..order).rev() {
        let s = 1u32 << k;
        let rx = (x >> k) & 1;
        let ry = (y >> k) & 1;
        d += ((3 * rx) ^ ry) as u64 * (s as u64 * s as u64);
        // The same reflections as `xy`, on the bits below this digit.
        let flip = (s - 1) & (rx & (ry ^ 1)).wrapping_neg();
        x ^= flip;
        y ^= flip;
        let swap = (x ^ y) & (ry ^ 1).wrapping_neg();
        x ^= swap;
        y ^= swap;
    }
    d
}

/// Cells laid on squares of the curve stacked downward: square 0 holds the first 4^order cells, square 1 under it the next, and so on, the last one filled as far as the cells go.
/// The order is the largest whose square the cells fill at least once, so there are one to three full squares and a part: as wide as it can be and at most four times as tall.
/// Each square ends in its bottom left corner and the next starts right under it, so the whole is one unbroken curve.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub order: u32,
    pub cells: u64,
}

impl Layout {
    /// The layout for `cells` cells, at least one (a device with no frame of RAM runs nothing: `ilog2` of 0 panics, loud).
    pub fn of(cells: u64) -> Layout {
        Layout { order: cells.ilog2() / 2, cells }
    }
    /// Cells across, each cut `sub` times in two each way (a cell is then 4^sub pixels, a square block of the finer curve).
    pub fn width(&self, sub: u32) -> u32 {
        1 << (self.order + sub)
    }
    /// Pixels in all, at `sub`.
    pub fn pixels(&self, sub: u32) -> u64 {
        self.cells << (2 * sub)
    }
    /// Rows that hold a pixel, at `sub`: the full squares, and the last square as far down as its cells reach (found by walking them: at most 4^order steps, once).
    pub fn height(&self, sub: u32) -> u64 {
        let per = 1u64 << (2 * self.order);
        let (full, part) = (self.cells / per, self.cells % per);
        let mut rows = 0;
        for d in 0..part {
            // The largest row of the walk is what is sought, not a limit put on one.
            rows = rows.max(xy(self.order, d).1 as u64 + 1);
        }
        (full * self.width(0) as u64 + rows) << sub
    }
    /// Where pixel `p` lies, at `sub`: (x across, y down from the first square's top).
    pub fn at(&self, sub: u32, p: u64) -> (u32, u64) {
        let o = self.order + sub;
        let (x, y) = xy(o, p & ((1u64 << (2 * o)) - 1));
        (x, ((p >> (2 * o)) << o) + y as u64)
    }
    /// The pixel at (x, y), at `sub`: `at`'s inverse; None where no cell lies (past the last cell, or `x` past the width).
    pub fn pixel(&self, sub: u32, x: u32, y: u64) -> Option<u64> {
        let o = self.order + sub;
        // WHY: the point is a finger's, anywhere on the page. PROOF: an `x` past the width has bits above the curve's, which `step` would read as a cell of a square that is not there; a `y` past the last row gives a pixel past the cells, refused below.
        if x >= self.width(sub) {
            return None;
        }
        let p = ((y >> o) << (2 * o)) + step(o, x, (y & ((1u64 << o) - 1)) as u32);
        (p < self.pixels(sub)).then_some(p)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn round_trip_and_neighbours() {
        for order in 0..=6 {
            let n = 1u64 << (2 * order);
            let mut seen = std::vec![false; n as usize];
            let mut last = None;
            for d in 0..n {
                let (x, y) = xy(order, d);
                assert!(x < 1 << order && y < 1 << order);
                assert_eq!(step(order, x, y), d);
                assert!(!seen[(y << order | x) as usize]);
                seen[(y << order | x) as usize] = true;
                if let Some((px, py)) = last {
                    assert_eq!(x.abs_diff(px) + y.abs_diff(py), 1, "order {order} step {d}");
                }
                last = Some((x, y));
            }
        }
    }

    #[test]
    fn starts_top_left_ends_bottom_left_top_half_first() {
        for order in 1..=7 {
            let n = 1u64 << (2 * order);
            let side = 1u32 << order;
            assert_eq!(xy(order, 0), (0, 0));
            assert_eq!(xy(order, n - 1), (0, side - 1));
            for d in 0..n / 2 {
                assert!(xy(order, d).1 < side / 2);
            }
            for d in n / 2..n {
                assert!(xy(order, d).1 >= side / 2);
            }
        }
    }

    #[test]
    fn nests() {
        for k in 0..=4 {
            for j in 0..=3 {
                for d in 0..1u64 << (2 * (k + j)) {
                    let (x, y) = xy(k + j, d);
                    assert_eq!((x >> j, y >> j), xy(k, d >> (2 * j)));
                }
            }
        }
    }

    #[test]
    fn layout_of_the_boards() {
        // husky: 12 GiB in 2 MiB frames, a square and a half.
        let h = Layout::of(6144);
        assert_eq!((h.order, h.width(0), h.height(0)), (6, 64, 96));
        assert_eq!((h.width(1), h.height(1), h.pixels(1)), (128, 192, 24576));
        // akita: 8 GiB, one square.
        let a = Layout::of(4096);
        assert_eq!((a.order, a.width(0), a.height(0)), (6, 64, 64));
        // One cell, and a count that is no power of four.
        assert_eq!((Layout::of(1).order, Layout::of(1).height(0)), (0, 1));
        assert_eq!(Layout::of(15).order, 1);
    }

    #[test]
    fn layout_round_trip_and_unbroken() {
        for cells in [1u64, 5, 16, 100, 6144] {
            let l = Layout::of(cells);
            for sub in 0..=1 {
                let mut last: Option<(u32, u64)> = None;
                let mut rows = 0;
                for p in 0..l.pixels(sub) {
                    let (x, y) = l.at(sub, p);
                    assert_eq!(l.pixel(sub, x, y), Some(p));
                    if let Some((px, py)) = last {
                        assert_eq!(x.abs_diff(px) as u64 + y.abs_diff(py), 1, "cells {cells} sub {sub} pixel {p}");
                    }
                    last = Some((x, y));
                    rows = rows.max(y + 1);
                }
                assert_eq!(rows, l.height(sub));
                assert_eq!(l.pixel(sub, l.width(sub), 0), None);
            }
        }
        // Past the last cell: husky's second square is half filled.
        let h = Layout::of(6144);
        assert_eq!(h.pixel(0, 0, 96), None);
        assert!(h.pixel(0, 63, 95).is_some());
    }

    #[test]
    fn a_frame_is_a_block() {
        // Each cell's 4^sub pixels fill exactly its square block.
        let l = Layout::of(6144);
        let sub = 2;
        for c in [0u64, 1, 4095, 4096, 6143] {
            let (cx, cy) = l.at(0, c);
            for q in 0..1u64 << (2 * sub) {
                let (x, y) = l.at(sub, (c << (2 * sub)) + q);
                assert_eq!((x >> sub, y >> sub), (cx, cy));
            }
        }
    }
}
