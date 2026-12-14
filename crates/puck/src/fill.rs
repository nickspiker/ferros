//! A fill: what lies behind a square's ink, worked out from numbers alone at every pixel of every frame the deck shows (owner, 2026-12-10, on the calendar repainting 1.8 million pixels on the CPU at each step of a drag: "Or we compute the spiral entirely on the GPU every frame and the CPU literally does lettering and lines").
//! A puck that sends one with its square (`call::SHOW`, rt.rs `show_filled`) draws only its ink into the square; the display's deck kernel (payloads/display/src/gpu_deck.rs `fill`) computes the fill under the ink at each glass pixel, so a face whose ground moves costs the puck nothing a pixel.
//! [`WeekSpiral::px`] is the same function on the CPU: the display's own draw when the GPU does not compose a circle, a puck's whole face on a display that takes no fill, the host's pictures, and what the kernel is checked against (tools/compose-check).
//!
//! The one kind so far is the calendar's ground, [`WeekSpiral`] (owner: "given an x and y value of the px, we should be able to work out what shade of grey or black it is", "should all be one function with a nice peak … fold and make a thin V that's one pixel wide so every op goes thru the same, then any negatives end up being black", "Then we twirl it", "we don't smooth foot the peak and see what it looks like").
//! Every line is one peak, 1 − e with e the squared distance to the line over the squared half width, and nothing where that is negative; no square root of a distance, no angle, no table:
//! - **The seven rays.** With (a, b) the pixel's direction from the centre turned so a ray lies along +a, cos 7θ and sin 7θ are the two parts of (a + ib)⁷, three complex multiplies, and 2(1 − cos 7θ) is (7θ)² near a ray: e = ρ²(1 − cos 7θ) · 2/49 over the half width squared.
//! - **The spiral, the twirl.** The same direction turned by an angle that grows with the radius, a turn a band: a line is where the turned direction points along +a again, and e = (1 − cos) · 2 (thick / 2π)² the same way. The turn's sine and cosine are a quarter angle's two short polynomials doubled twice.
//! - Both take 1 − cos as sin² / (1 + cos) (`off`): the same number, with its bits kept where the cosine is a rounding from 1.
//! - **The two circles** (the hole's edge and the rim), each e = (ρ² − R²)² / 4R²: ρ − R squared, to a part in R, with no root.
//! The lines share one colour and one opacity, so their peaks join as layers of it do under one another: what shows thru all of them is the product of what each lets thru, the e's each held at 1.
//! Under the lines: black between the hole and the rim; in the hole and on the ring outside the rim a ground that shades with the radius, a quadratic in w (1 at the hole's centre and at the circle's edge, 0 at the hole's edge and at the rim).


/// The fills a SHOW may carry: its kind byte.
pub const WEEK_SPIRAL: u8 = 1;

/// The calendar's ground, in the square's own pixels from its centre (x right, y down), for a square `2 * edge` pixels a side.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WeekSpiral {
    /// The hole's radius, the spiral's rim and the circle's own radius.
    pub hole: f32,
    pub rim: f32,
    pub edge: f32,
    /// The spiral: at radius ρ the twirl is `turn − ρ · per_thick` turns (`per_thick` one over a band's thickness), and a line lies where that plus the pixel's own angle (turns clockwise from the square's up) is whole.
    pub turn: f32,
    pub per_thick: f32,
    /// The rays: the cosine and sine of one ray's angle, clockwise from the square's up; the other six a seventh of a turn apart.
    pub ray: (f32, f32),
    /// A line's half width in glass pixels: its peak is whole on the line and nothing this far from it.
    pub width: f32,
    /// The lines' colour as an opaque pixel's light (R, G, B, 16-bit: 65535 less its darkness) and their opacity (16-bit).
    pub line: [u16; 4],
    /// The grounds' light a channel (R, G, B), lowest power first: `ground[0] + w · (ground[1] + w · ground[2])`.
    pub ground: [[f32; 3]; 3],
}

/// A [`WeekSpiral`] on the wire: its eight numbers, its line and its ground, little-endian, in the struct's order.
pub const WEEK_SPIRAL_BYTES: usize = 8 * 4 + 4 * 2 + 9 * 4;

/// What the pixel's sum runs on, each made once a frame from a [`WeekSpiral`] and the scale it is shown at: the deck kernel's words (payloads/display/src/gpu_layout.rs `fill`) are these.
#[derive(Clone, Copy)]
pub struct Consts {
    /// The hole's and the rim's radius squared.
    pub hole2: f32,
    pub rim2: f32,
    /// The circles' e from (ρ² − R²)²: 1 / (4 R² w²), w the half width in the square's pixels.
    pub kh: f32,
    pub kr: f32,
    /// The grounds' w: 1 − ρ² · `per_hole2` in the hole, ((ρ − rim) · `per_ring`)² on the ring.
    pub per_hole2: f32,
    pub rim: f32,
    pub per_ring: f32,
    /// The twirl's turns: `turn − ρ · per_thick`.
    pub turn: f32,
    pub per_thick: f32,
    /// The spiral's e from 1 − cos: 2 (thick / 2π)² / w². The rays' from ρ² (1 − cos 7θ): (2 / 49) / w².
    pub ks: f32,
    pub kd: f32,
    /// The rays' turn.
    pub rc: f32,
    pub rs: f32,
}

/// A quarter angle's cosine and sine (|x| ≤ π/4) as polynomials in x², lowest power first: Taylor's, the first term left out being 2.5 · 10^-8 of the cosine and 1.8 · 10^-9 of the sine at the end of the range.
/// Doubled twice they give the whole angle's to about 10^-7, against the 6 · 10^-7 a line a twentieth of a pixel off its place on the thickest band (a turn across 400 pixels) would need.
pub const COS: [f32; 5] = [1., -1. / 2., 1. / 24., -1. / 720., 1. / 40320.];
pub const SIN: [f32; 5] = [1., -1. / 6., 1. / 120., -1. / 5040., 1. / 362880.];

/// floor, branchless, exact for |x| under 2^31 (as ferros_faces' `floor_px`): the twirl's turns are a few dozen at most.
#[inline]
fn floor(x: f32) -> f32 {
    let t = x as i32 as f32;
    t - (t > x) as i32 as f32
}

/// The fold's far side: e held at 1, where the peak 1 − e is nothing (owner: "any negatives end up being black").
/// The branch is the fold itself, not a guard: past the half width a line shows nothing, at any distance.
#[inline]
fn fold(e: f32) -> f32 {
    if e < 1. { e } else { 1. }
}

/// A line's e from the cosine and sine of the angle off it: (1 − cos) · `gain`, summed as sin² / (1 + cos), the same number with its bits kept where the cosine is a rounding from 1 (1 − cos itself was off by a fiftieth of a peak at the rim of a 1344-pixel face and a fifteenth at 2000, measured 2026-12-10; this form by under a thousandth).
/// On the far half of the turn (cos at most 0, where 1 + cos reaches 0) nothing shows: the line is a quarter turn off or more there, past the half width unless the face is a few pixels across.
#[inline]
fn off(c: f32, s: f32, gain: f32) -> f32 {
    if c > 0. { fold(s * s * gain / (1. + c)) } else { 1. }
}

impl WeekSpiral {
    /// The wire form.
    pub fn to_bytes(&self) -> [u8; WEEK_SPIRAL_BYTES] {
        let mut b = [0u8; WEEK_SPIRAL_BYTES];
        let f = [self.hole, self.rim, self.edge, self.turn, self.per_thick, self.ray.0, self.ray.1, self.width];
        for (k, v) in f.iter().enumerate() {
            b[4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (k, v) in self.line.iter().enumerate() {
            b[32 + 2 * k..34 + 2 * k].copy_from_slice(&v.to_le_bytes());
        }
        for (k, v) in self.ground.iter().flatten().enumerate() {
            b[40 + 4 * k..44 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// From the wire form. Every bit pattern is a fill: the numbers reach no address, and a puck that sends nonsense gets nonsense in its own circle.
    pub fn from_bytes(b: &[u8; WEEK_SPIRAL_BYTES]) -> WeekSpiral {
        let f = |k: usize| f32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
        let u = |k: usize| u16::from_le_bytes([b[32 + 2 * k], b[33 + 2 * k]]);
        let g = |k: usize| f(10 + k);
        WeekSpiral { hole: f(0), rim: f(1), edge: f(2), turn: f(3), per_thick: f(4), ray: (f(5), f(6)), width: f(7), line: [u(0), u(1), u(2), u(3)], ground: [[g(0), g(1), g(2)], [g(3), g(4), g(5)], [g(6), g(7), g(8)]] }
    }

    /// The sum's constants at `per_glass` glass pixels a square pixel (1 while the circle is shown at the size its square was drawn at): a line's half width is `width` glass pixels at every zoom.
    pub fn consts(&self, per_glass: f32) -> Consts {
        let per_w = per_glass / self.width;
        let per_w2 = per_w * per_w;
        let (hole2, rim2) = (self.hole * self.hole, self.rim * self.rim);
        let thick_per_tau = 1. / (core::f32::consts::TAU * self.per_thick);
        Consts {
            hole2,
            rim2,
            kh: per_w2 / (4. * hole2),
            kr: per_w2 / (4. * rim2),
            per_hole2: 1. / hole2,
            rim: self.rim,
            per_ring: 1. / (self.edge - self.rim),
            turn: self.turn,
            per_thick: self.per_thick,
            ks: 2. * thick_per_tau * thick_per_tau * per_w2,
            kd: (2. / 49.) * per_w2,
            rc: self.ray.0,
            rs: self.ray.1,
        }
    }

    /// The lines' pixel as the canvas holds one (light, premultiplied): R, G, B each by the opacity, and the opacity.
    pub fn line_light(&self) -> [u16; 4] {
        let a = self.line[3] as u32;
        // Each by the opacity's count of 65536ths (its 65535 the marker for one whole), floored by the shift.
        let w = crate::square::whole(a);
        let l = |k: usize| (self.line[k] as u32 * w >> 16) as u16;
        [l(0), l(1), l(2), a as u16]
    }

    /// The fill at (x, y) from the square's centre: an opaque G2t16 pixel (α, then the darkness of R, G, B).
    /// The deck kernel's sum step for step (gpu_deck.rs `fill`), in the same f32.
    pub fn px(&self, k: &Consts, x: f32, y: f32) -> u64 {
        let q = x * x + y * y;
        let (dh, dr) = (q - k.hole2, q - k.rim2);
        let (eh, er) = (fold(dh * dh * k.kh), fold(dr * dr * k.kr));
        let ground = |w: f32| -> u64 {
            let l = |c: usize| (self.ground[0][c] + w * (self.ground[1][c] + w * self.ground[2][c])) as u32 as u64 & 0xFFFF;
            0xFFFF << 48 | (0xFFFF - l(0)) << 32 | (0xFFFF - l(1)) << 16 | (0xFFFF - l(2))
        };
        let (thru, back) = if q < k.hole2 {
            (eh, ground(1. - q * k.per_hole2))
        } else if q > k.rim2 {
            let t = (libm::sqrtf(q) - k.rim) * k.per_ring;
            (er, ground(t * t))
        } else {
            // The direction from the centre as (cos, sin) of the angle clockwise from up: q is at least the hole's radius squared here, so the root's reciprocal is finite.
            let per_rho = 1. / libm::sqrtf(q);
            let rho = q * per_rho;
            let (nx, ny) = (-y * per_rho, x * per_rho);
            // The rays: the direction turned back by the rays' turn, to its seventh power.
            let (a, b) = (nx * k.rc + ny * k.rs, ny * k.rc - nx * k.rs);
            let (a2, b2) = (a * a - b * b, 2. * a * b);
            let (a3, b3) = (a2 * a - b2 * b, a2 * b + b2 * a);
            let (a4, b4) = (a2 * a2 - b2 * b2, 2. * a2 * b2);
            let (c7, s7) = (a3 * a4 - b3 * b4, a3 * b4 + b3 * a4);
            let ed = off(c7, s7, q * k.kd);
            // The twirl: the turn at this radius, its nearest whole taken off, a quarter of its angle thru the polynomials, doubled twice.
            let v = k.turn - rho * k.per_thick;
            let t = v - floor(v + 0.5);
            let xq = t * core::f32::consts::FRAC_PI_2;
            let x2 = xq * xq;
            let c = COS[0] + x2 * (COS[1] + x2 * (COS[2] + x2 * (COS[3] + x2 * COS[4])));
            let s = xq * (SIN[0] + x2 * (SIN[1] + x2 * (SIN[2] + x2 * (SIN[3] + x2 * SIN[4]))));
            let (c, s) = (c * c - s * s, 2. * c * s);
            let (c, s) = (c * c - s * s, 2. * c * s);
            let es = off(c * nx - s * ny, c * ny + s * nx, k.ks);
            (ed * es * eh * er, 0xFFFF << 48 | 0xFFFF_FFFF_FFFF)
        };
        // The lines' coverage, Q15 as the kernel's lane scale takes it, held at whole.
        // WHY the hold: rounding can carry a cosine an ulp past 1 and so an e under 0, and the numbers are a puck's, any bits at all; the lane scale's product is proven only to 2^15.
        let c = ((1. - thru) * (1 << 15) as f32) as u32;
        let c = if c > 1 << 15 { 1 << 15 } else { c };
        let [lr, lg, lb, la] = self.line_light().map(|v| v as u64);
        // The line under the coverage in front of the ground, in light as the kernel sums it (gpu_deck.rs `scale`, then `under`): each lane the line's light by the coverage (2^15 one whole, floored) plus the ground's light in the room the line's α leaves (65536 one whole, floored).
        // In light, not in darkness: a floor in darkness is a ceiling in light, a step of 65535 apart from the kernel's on most pixels. The pixel is opaque, so its darkness is 65535 less its light.
        let c = c as u64;
        let room = 0x1_0000 - (la * c >> 15);
        let lane = |light: u64, sh: u32| -> u64 { (0xFFFF - ((light * c >> 15) + ((0xFFFF - (back >> sh & 0xFFFF)) * room >> 16))) << sh };
        0xFFFF << 48 | lane(lr, 32) | lane(lg, 16) | lane(lb, 0)
    }
}
