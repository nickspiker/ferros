//! The ferros mark: logo.vsf's `roe` ring segments and pie sectors (tools/logo-vsf), drawn at the size the window needs by vsf's own analytic rasterizer, then held as a fluor layer (α + darkness, G2t16) that composes under whatever is in front of it.
//! The shapes stay analytic: a resize draws them again from the geometry, never scales pixels.

use fluor::pixel::{G2t16, Pixel};
use vsf::VsfType;
use vsf::colour::convert::delinearize_gamma2tanh_bits_f32;

/// The mark drawn at one size.
pub struct Mark {
    scene: VsfType,
    pub side: usize,
    /// `side × side` pixels, α + straight darkness at 16 bits, ready for `under`.
    pub pixels: Vec<G2t16>,
}

impl Mark {
    /// The scene read from the release's logo document; nothing drawn yet.
    pub fn read(doc: &[u8]) -> Result<Mark, String> {
        let scene = vsf::types::renderable::read_scene(doc)?;
        Ok(Mark { scene, side: 0, pixels: Vec::new() })
    }

    /// Draw the mark `side` pixels square, if it is not that size already.
    pub fn draw(&mut self, side: usize) {
        if side == self.side && !self.pixels.is_empty() || side == 0 {
            return;
        }
        let r = vsf::raster::render_fitted(&self.scene, side, side, ([0., 0.], [1., 1.]));
        let one = G2t16::ONE as f32;
        self.pixels = r
            .image
            .rgba
            .iter()
            .map(|p| {
                // Premultiplied linear VSF RGB and coverage: the straight light is the colour over the coverage, encoded as a 16-bit g2t code; darkness is its complement, and the coverage is the α (fluor's `under` premultiplies as it composes).
                let a = p[3];
                if a <= 0. {
                    return G2t16::EMPTY;
                }
                let code = |c: f32| delinearize_gamma2tanh_bits_f32(c / a, 16);
                let dark = [p[0], p[1], p[2]].map(|c| G2t16::ONE - code(c));
                G2t16::from_channels((a * one) as u32, dark)
            })
            .collect();
        self.side = side;
    }
}

/// The mark's glow: its coverage spread wide (`Mark::glow`), a field `side + 2 pad` square with the mark's box at (`pad`, `pad`), each value the spread coverage in [0, 1] scaled so the brightest is 1.
pub struct Glow {
    pub side: usize,
    pub pad: usize,
    pub field: Vec<f32>,
}

impl Mark {
    /// The glow behind the mark (owner, 2026-11-30: "a fast pass linear time gaussian of the logo alpha: left/right side of window, run it five times, do it vertically"): the coverage on a field `pad = 5 radius` wider than the mark on every side (where the fifth pass's reach ends), a box blur `2 radius + 1` wide run five times along the rows and five down the columns, each pass a running sum (linear in the pixels, whatever the radius), which is a gaussian to within a few percent; then scaled so its peak is 1.
    /// Drawn for the size the mark holds (`draw` first).
    pub fn glow(&self, radius: usize) -> Glow {
        let side = self.side;
        let pad = 5 * radius;
        let n = side + 2 * pad;
        let one = G2t16::ONE as f32;
        let mut field = vec![0f32; n * n];
        for y in 0..side {
            for x in 0..side {
                field[(y + pad) * n + x + pad] = self.pixels[y * side + x].alpha() as f32 / one;
            }
        }
        let mut line = vec![0f32; n];
        let mut sums = vec![0f32; n + 1];
        // One pass along a line of `n` values: prefix sums, then each value the mean of the window round it, the window cut at the ends (nothing lies beyond the field).
        let pass = |line: &mut [f32], sums: &mut [f32]| {
            sums[0] = 0.;
            for i in 0..n {
                sums[i + 1] = sums[i] + line[i];
            }
            let k = 1. / (2 * radius + 1) as f32;
            for i in 0..n {
                let (lo, hi) = (i.saturating_sub(radius), (i + radius + 1).min(n));
                line[i] = (sums[hi] - sums[lo]) * k;
            }
        };
        for _ in 0..5 {
            for y in 0..n {
                line.copy_from_slice(&field[y * n..(y + 1) * n]);
                pass(&mut line, &mut sums);
                field[y * n..(y + 1) * n].copy_from_slice(&line);
            }
        }
        for _ in 0..5 {
            for x in 0..n {
                for y in 0..n {
                    line[y] = field[y * n + x];
                }
                pass(&mut line, &mut sums);
                for y in 0..n {
                    field[y * n + x] = line[y];
                }
            }
        }
        let top = field.iter().cloned().fold(0f32, f32::max);
        if top > 0. {
            let g = 1. / top;
            for v in &mut field {
                *v *= g;
            }
        }
        Glow { side, pad, field }
    }
}

