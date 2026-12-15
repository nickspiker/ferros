//! The dozenal dial's geometry (owner, 2026-12-14, with two drawings: "For the dozenal calculator, whatever you think fits for the outer operators. However you think would be best to kinda squish it to make it fit the circle").
//!
//! - **The grid.** Hexagons with a point up, a cell's width the unit: the middle cell and the six round it are the readout, the twelve of the next ring the digits (twelve o'clock is 0, clockwise, a clock's own places), the eighteen of the ring after the operators.
//! - **The squish.** A point of the unit disc that plain scaling would put p cells from the middle, in the direction θ, lies p · (1 + (A + B · p) · cos 6θ) cells out in that same direction: the cells toward the grid's corners drawn in and those toward its sides let out by a share of their own distance, inner points and outer alike, so each hexagonal ring of the grid is a circle of the disc (owner, 2026-12-15: "distort the grid smoothly such that the centerpoint of the inner honeycomb centers are all at the same radi from the center", then of a first form whose term grew as the sixth power: "the linear out idea rather than the squared distort out ... it seems to stretch the outer points too far and the inner points not enough"). A and B are the two numbers that put both rings' middles on circles: the twelve digits' lie 2 and √3 cells out on the grid, the eighteen operators' 3 and √7. A direction has no meaning at the middle itself, so there the term is faded in over the first cell (`S`), which leaves the squish smooth to the sixth order at that one point and at every order everywhere else.
//! - **The rim.** A key of the outer ring has no neighbour beyond it, so it runs to the circle: the grid's cells past the third ring belong to the nearest key of the third.
//! - **The face** (`Face`): the readout is a disc and the outer keys part along rays from the middle; the rest of each key's outline is the honeycomb's.
//! - Nothing here draws: dial.rs paints and hits thru these, and the host's tests run them.

/// The squish: the disc's radius in cell widths.
pub const C: f32 = 3. + 1. / (1 << 2) as f32;
/// The squish's two numbers, the grid's own and no knobs: the hexagon's term is (A + B · p) · cos 6θ for a point plain scaling would put p cells out.
/// The digits' ring is a circle when the term is 7 − 4√3 at p = (2 + √3) / 2 (then a corner cell is at 2 and a side cell at √3), the operators' when it is 1/11 at p = 11/4 (3 and √7, the side cell 19.1 degrees off the corner, where cos 6θ is −5/12); A and B are the line thru both, the fade (`S`) reckoned in.
pub const A: f32 = 0.032314249;
pub const B: f32 = 0.021320819;
/// Where the term fades in, cells from the middle: p⁶ / (p⁶ + S⁶) of it is there, all but a 240th by the digits' ring.
pub const S: f32 = 0.75;
/// The rows' spacing in cell widths (√3/2).
pub const ROW: f32 = 0.866_025_4;
/// Farther than any edge of a cell from a point of it: the distance said for an edge that is not there.
pub const FAR: f32 = (1 << 3) as f32;
/// The six neighbours of a cell, as steps of (a, b).
pub const NEAR: [(i32, i32); 6] = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)];

/// What a cell is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Readout,
    /// A digit, 0 at twelve o'clock and clockwise.
    Digit(usize),
    /// A key of the outer ring, 0 the first clockwise of twelve o'clock.
    Outer(usize),
}

/// Re(z⁶) for z = x + iy.
fn six(x: f32, y: f32) -> f32 {
    let (x2, y2) = (x * x, y * y);
    (x2 - y2) * (x2 * x2 - 14. * x2 * y2 + y2 * y2)
}

/// A point of the unit disc on the grid, and the grid's lengths per disc length there (the geometric mean of along the radius and across it).
pub fn warp(x: f32, y: f32) -> (f32, f32, f32) {
    warp_by(x, y, C)
}

/// The hexagon's term at a point of the disc for a disc `c` cells in radius: (the term, what it adds to the grid's lengths along the radius beyond the term itself).
fn term(x: f32, y: f32, c: f32) -> (f32, f32) {
    let p2 = c * c * (x * x + y * y);
    let p = f32::sqrt(p2);
    let c2 = c * c;
    let s6 = S * S * S * S * S * S;
    let den = p2 * p2 * p2 + s6;
    // cos 6θ times the fade: Re(z⁶) · c⁶ over p⁶ + S⁶, with no division at the middle.
    let turn = six(x, y) * c2 * c2 * c2 / den;
    ((A + B * p) * turn, turn * (B * p + (A + B * p) * 6. * s6 / den))
}

/// `warp` with the disc's radius `c` cell widths.
pub fn warp_by(x: f32, y: f32, c: f32) -> (f32, f32, f32) {
    let (t, grow) = term(x, y, c);
    let across = c * (1. + t);
    let along = c * (1. + t + grow);
    (x * across, y * across, f32::sqrt(along * across))
}

/// The disc's point for a point of the grid other than the middle: Newton's steps along the radius, on which the squish is c · r · (1 + the term).
pub fn unwarp(qx: f32, qy: f32) -> (f32, f32) {
    unwarp_by(qx, qy, C)
}

/// `unwarp` with the disc's radius `c` cell widths.
pub fn unwarp_by(qx: f32, qy: f32, c: f32) -> (f32, f32) {
    let big = f32::sqrt(qx * qx + qy * qy);
    let (ux, uy) = (qx / big, qy / big);
    let mut r = big / c;
    for _ in 0..1 << 3 {
        let (t, grow) = term(ux * r, uy * r, c);
        r -= (c * r * (1. + t) - big) / (c * (1. + t + grow));
    }
    (ux * r, uy * r)
}

/// A cell's ring: 0 the middle.
pub fn ring(a: i32, b: i32) -> i32 {
    a.abs().max(b.abs()).max((a + b).abs())
}

/// A cell's middle on the grid.
pub fn centre(a: i32, b: i32) -> (f32, f32) {
    (a as f32 + b as f32 * 0.5, b as f32 * ROW)
}

/// The key holding a point of the grid: the cell whose middle is nearest, and past the third ring the nearest cell of the third (the disc reaches C · (1 + A + B · C) at the most, 3.58 widths, and the fifth ring begins at 3.75, so only the fourth is ever met).
pub fn cell(qx: f32, qy: f32) -> (i32, i32) {
    let fb = qy * (1. / ROW);
    let fa = qx - fb * 0.5;
    let fc = -fa - fb;
    // The nearest whole of each of the three, the one that moved most then set from the other two.
    let (mut a, mut b, c) = (f32::floor(fa + 0.5), f32::floor(fb + 0.5), f32::floor(fc + 0.5));
    let (da, db, dc) = ((a - fa).abs(), (b - fb).abs(), (c - fc).abs());
    if da > db && da > dc {
        a = -b - c;
    } else if db > dc {
        b = -a - c;
    }
    let (a, b) = (a as i32, b as i32);
    if ring(a, b) <= 3 {
        return (a, b);
    }
    let mut best = ((a, b), f32::MAX);
    for (da, db) in NEAR {
        let n = (a + da, b + db);
        if ring(n.0, n.1) == 3 {
            let (cx, cy) = centre(n.0, n.1);
            let d = (qx - cx) * (qx - cx) + (qy - cy) * (qy - cy);
            if d < best.1 {
                best = (n, d);
            }
        }
    }
    best.0
}

/// A cell of the first three rings in a table of 49.
pub fn slot(a: i32, b: i32) -> usize {
    ((a + 3) * 7 + b + 3) as usize
}

/// What a cell of the first three rings is.
pub fn place(a: i32, b: i32) -> Place {
    let n = ring(a, b);
    if n <= 1 {
        return Place::Readout;
    }
    // The middle's turn from twelve o'clock, clockwise, in [0, 1) (y is down).
    let (x, y) = centre(a, b);
    let t = f32::atan2(x, -y) * (1. / core::f32::consts::TAU);
    let t = if t < 0. { t + 1. } else { t };
    if n == 2 {
        // The twelve sit on the twelfths: half a key on, the floor is the key, and twelve itself is 0 again.
        let k = (t * 12. + 0.5) as usize;
        Place::Digit(if k == 12 { 0 } else { k })
    } else {
        // The eighteen sit near the middles of the eighteenths (0.545, 1.5, 2.455 and so on round).
        Place::Outer((t * 18.) as usize)
    }
}

/// Which of a cell's six sides are edges of its key: the sides toward another key (not past the third ring, where the key runs to the rim, and not between two cells of the readout), bit k for `NEAR[k]`.
pub fn sides(a: i32, b: i32) -> u8 {
    let own = ring(a, b);
    let mut m = 0;
    for (k, (da, db)) in NEAR.iter().enumerate() {
        let n = ring(a + da, b + db);
        if n <= 3 && !(own <= 1 && n <= 1) {
            m |= 1 << k;
        }
    }
    m
}

/// A point's two least distances in from the edges of its key, in cell widths (`FAR` where there is no such edge).
pub fn inside(qx: f32, qy: f32, a: i32, b: i32, sides: u8) -> (f32, f32) {
    let (cx, cy) = centre(a, b);
    let (px, py) = (qx - cx, qy - cy);
    let (mut lo, mut hi) = (FAR, FAR);
    for (k, (da, db)) in NEAR.iter().enumerate() {
        if sides >> k & 1 == 1 {
            let (ux, uy) = centre(*da, *db);
            let d = 0.5 - (px * ux + py * uy);
            if d < lo {
                hi = lo;
                lo = d;
            } else if d < hi {
                hi = d;
            }
        }
    }
    (lo, hi)
}

/// The decimal dial (owner, 2026-12-15: "Can we use the penta soccer ball idea to get ten since it divides like shit?"): the same grid with one of its six sextants left out and the five that stay opened to fill the turn, as the hexagons round a football's pentagon lie. The middle cell is then a pentagon, the rings hold 5, 10 and 15 cells: the middle and the five the readout, the ten the digits, the fifteen the operators.
/// A point z of the disc lies at z^(6/5) of the six-fold disc (its turn within its fifth made that within a sextant, its radius to the 6/5: the one way that changes no angle), and from there on the grid as `warp` has it. Each fifth is the same sextant of the grid, so a key is its fifth and its cell in that sextant.
pub mod five {
    use super::{cell, centre, ring, Place};
    use core::f32::consts::TAU;

    /// The sextant every fifth is drawn from: between the grid's neighbour directions (1, 0) and (1/2, √3/2), a sixth of a turn.
    const SIXTH: f32 = TAU / 6.;
    /// The disc's radius in cell widths: a little more than the dozenal dial's, since the turn's opening makes the middle cells larger and the outer ones smaller, and a wider disc gives the outer ring more of its cells. It reaches C · (1 + A + B · C) at the most, 3.65 widths, short of the fifth ring's 3.75 by more than the rim's last pixel.
    pub const C: f32 = 3. + 5. / (1 << 4) as f32;

    /// A point of the unit disc on the grid (in the one sextant), the grid's lengths per disc length there, and its fifth: fifth 0 is centred on twelve o'clock, the fifths clockwise.
    pub fn warp(x: f32, y: f32) -> (f32, f32, f32, usize) {
        let r = f32::sqrt(x * x + y * y);
        // The turn from the first fifth's start (a tenth before twelve o'clock), clockwise, in fifths: [0, 5).
        let t = f32::atan2(x, -y) * (1. / TAU);
        let v = (if t < -0.1 { t + 1.1 } else { t + 0.1 }) * 5.;
        let s = v as usize;
        let (s, part) = if s >= 5 { (0, 0.) } else { (s, v - s as f32) };
        let grown = f32::powf(r, 0.2);
        let big = r * grown;
        let (qx, qy, scale) = super::warp_by(big * f32::cos(part * SIXTH), big * f32::sin(part * SIXTH), C);
        (qx, qy, scale * 1.2 * grown, s)
    }

    /// The key a cell of the sextant is, as its fifth and the cell with its middle inside that fifth: a cell on the sextant's far side (a = 0) is the next fifth's cell on its near side.
    pub fn key(s: usize, a: i32, b: i32) -> (usize, i32, i32) {
        if a == 0 && b > 0 { (if s == 4 { 0 } else { s + 1 }, b, 0) } else { (s, a, b) }
    }

    /// The key at a point of the grid in fifth s.
    pub fn at(qx: f32, qy: f32, s: usize) -> (usize, i32, i32) {
        let (a, b) = cell(qx, qy);
        key(s, a, b)
    }

    /// A key in a table of 81: the readout's cells are all the last.
    pub fn slot(s: usize, a: i32, b: i32) -> usize {
        if ring(a, b) <= 1 { 80 } else { s * 16 + (a * 4 + b) as usize }
    }

    /// What a key is: of the ten digits the even ones are the fifths' middles (0 at twelve o'clock) and the odd ones their starts; of the fifteen outer keys, 0 is the first clockwise of twelve o'clock.
    pub fn place(s: usize, a: i32, b: i32) -> Place {
        match (ring(a, b), b) {
            (0 | 1, _) => Place::Readout,
            (2, 0) => Place::Digit((2 * s + 9) % 10),
            (2, _) => Place::Digit(2 * s),
            (_, 0) => Place::Outer((3 * s + 13) % 15),
            (_, 1) => Place::Outer((3 * s + 14) % 15),
            _ => Place::Outer(3 * s),
        }
    }

    /// The six cells of a fifth, by ring: one of the readout, two digits, three outer keys.
    pub const CELLS: [(i32, i32); 6] = [(1, 0), (2, 0), (1, 1), (3, 0), (2, 1), (1, 2)];

    /// The disc's point for a point of the grid (in the sextant, not the middle) in fifth s.
    pub fn unwarp(qx: f32, qy: f32, s: usize) -> (f32, f32) {
        let (ux, uy) = super::unwarp_by(qx, qy, C);
        let r = f32::powf(f32::sqrt(ux * ux + uy * uy), 5. / 6.);
        let t = ((s as f32 + f32::atan2(uy, ux) * (1. / SIXTH)) * 0.2 - 0.1) * TAU;
        (r * f32::sin(t), -r * f32::cos(t))
    }

    /// A key's middle on the disc.
    pub fn middle(s: usize, a: i32, b: i32) -> (f32, f32) {
        let (cx, cy) = centre(a, b);
        unwarp(cx, cy, s)
    }
}

/// A dial as it is drawn and hit (dial.rs), over the grid and its squish: the readout a disc (owner, 2026-12-15, of a picture of it: "I like that more than I thought. build it right!"), so every digit has the same inner edge, an arc of that circle, where the honeycomb's own outline gave the digits in its notches longer cells than the others; and the seams between the outer keys rays from the middle (the same day: "how we get the outre honeycomb rays to go thru the center, rather than align with the honeycomb grid"). The digits' other edges, and the outer keys' inner ones, are the honeycomb's.
pub struct Face {
    five: bool,
    /// The readout's radius, of the disc's.
    pub core: f32,
    /// The ray between outer key j and the next clockwise, a unit vector from the middle.
    rays: Vec<(f32, f32)>,
    /// A cell's digit or outer key, by its table entry (`slot`, or `five::slot`).
    key_of: [u8; 81],
    /// Which sides of a grid cell are its key's honeycomb edges (`slot`): a digit's toward the digits beside it and the outer keys, an outer key's toward the digits.
    sides: [u8; 49],
    /// Each digit's middle on the disc, and each outer key's with the point half a cell in from it.
    pub digits: Vec<(f32, f32)>,
    pub outer: Vec<((f32, f32), (f32, f32))>,
}

/// Where the readout's edge lies, in cells from the middle under plain scaling: (1 + √3) / 2, midway between the two distances at which the digits' cells would begin on the honeycomb (half a cell inside 2 and inside √3).
const CORE: f32 = 1.366_025_4;

impl Face {
    pub fn new(five: bool) -> Face {
        let core = if five { f32::powf(CORE / five::C, 5. / 6.) } else { CORE / C };
        let (digits_n, outer_n) = if five { (10, 15) } else { (12, 18) };
        let mut f = Face { five, core, rays: vec![(0., 0.); outer_n], key_of: [0; 81], sides: [0; 49], digits: vec![(0., 0.); digits_n], outer: vec![((0., 0.), (0., 0.)); outer_n] };
        // Each key's cell, table entry, middle and the point half a cell in.
        let mut each = |place: Place, at: usize, mid: (f32, f32), inner: (f32, f32)| match place {
            Place::Digit(k) => {
                f.key_of[at] = k as u8;
                f.digits[k] = mid;
            }
            Place::Outer(j) => {
                f.key_of[at] = j as u8;
                f.outer[j] = (mid, inner);
            }
            Place::Readout => {}
        };
        let inward = |a: i32, b: i32| {
            let (cx, cy) = centre(a, b);
            let far = f32::sqrt(cx * cx + cy * cy);
            (cx * (1. - 0.5 / far), cy * (1. - 0.5 / far))
        };
        if five {
            for s in 0..5 {
                for (a, b) in five::CELLS {
                    let (ix, iy) = inward(a, b);
                    each(five::place(s, a, b), five::slot(s, a, b), five::middle(s, a, b), five::unwarp(ix, iy, s));
                }
            }
        } else {
            for a in -3i32..=3 {
                for b in -3i32..=3 {
                    if ring(a, b) >= 2 && ring(a, b) <= 3 {
                        let ((cx, cy), (ix, iy)) = (centre(a, b), inward(a, b));
                        each(place(a, b), slot(a, b), unwarp(cx, cy), unwarp(ix, iy));
                    }
                }
            }
        }
        // The ray between two outer keys: midway between their middles' directions, which lie at one radius, so it is the line every point of which is as far from the one as from the other.
        for j in 0..outer_n {
            let ((ax, ay), (bx, by)) = (f.outer[j].0, f.outer[(j + 1) % outer_n].0);
            let (mx, my) = (ax + bx, ay + by);
            let len = f32::sqrt(mx * mx + my * my);
            f.rays[j] = (mx / len, my / len);
        }
        for a in -3i32..=3 {
            for b in -3i32..=3 {
                let own = ring(a, b);
                if own == 2 || own == 3 {
                    for (k, (da, db)) in NEAR.iter().enumerate() {
                        let n = ring(a + da, b + db);
                        if (own == 2 && (n == 2 || n == 3)) || (own == 3 && n == 2) {
                            f.sides[slot(a, b)] |= 1 << k;
                        }
                    }
                }
            }
        }
        f
    }

    /// The grid's lengths per disc length at a point of the disc.
    pub fn scale(&self, x: f32, y: f32) -> f32 {
        if self.five { five::warp(x, y).2 } else { warp(x, y).2 }
    }

    /// The key at a point of the unit disc, and the point's distances in from that key's edges, of the disc's radius (`FAR` for an edge it has not).
    pub fn at(&self, x: f32, y: f32) -> (Place, [f32; 4]) {
        let r = f32::sqrt(x * x + y * y);
        if r < self.core {
            return (Place::Readout, [self.core - r, FAR, FAR, FAR]);
        }
        let (qx, qy, scale, s) = if self.five {
            five::warp(x, y)
        } else {
            let (qx, qy, scale) = warp(x, y);
            (qx, qy, scale, 0)
        };
        let (mut a, mut b) = cell(qx, qy);
        // A cell of the readout's past the circle: the nearest digit's (a readout cell has two or three digits beside it).
        if ring(a, b) <= 1 {
            let mut best = ((a, b), f32::MAX);
            for (da, db) in NEAR {
                let n = (a + da, b + db);
                if ring(n.0, n.1) == 2 {
                    let (cx, cy) = centre(n.0, n.1);
                    let d = (qx - cx) * (qx - cx) + (qy - cy) * (qy - cy);
                    if d < best.1 {
                        best = (n, d);
                    }
                }
            }
            (a, b) = best.0;
        }
        let key = self.key_of[if self.five {
            let (s, ka, kb) = five::key(s, a, b);
            five::slot(s, ka, kb)
        } else {
            slot(a, b)
        }] as usize;
        let (lo, hi) = inside(qx, qy, a, b, self.sides[slot(a, b)]);
        let (lo, hi) = (lo / scale, hi / scale);
        if ring(a, b) == 2 {
            return (Place::Digit(key), [lo, hi, r - self.core, FAR]);
        }
        // An outer key is the stretch of its ring between two rays: a point of the cell past one of them is the next key's. Which side of a ray: the cross product with it, positive clockwise of it (y is down).
        let n = self.rays.len();
        let side = |j: usize| self.rays[j].0 * y - self.rays[j].1 * x;
        let before = |j: usize| if j == 0 { n - 1 } else { j - 1 };
        let key = if side(key) > 0. {
            if key + 1 == n { 0 } else { key + 1 }
        } else if side(before(key)) < 0. {
            before(key)
        } else {
            key
        };
        (Place::Outer(key), [lo, hi, -side(key), side(before(key))])
    }
}
