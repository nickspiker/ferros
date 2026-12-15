//! The dozenal dial's geometry (owner, 2026-12-14, with two drawings: "For the dozenal calculator, whatever you think fits for the outer operators. However you think would be best to kinda squish it to make it fit the circle").
//!
//! - **The grid.** Hexagons with a point up, a cell's width the unit: the middle cell and the six round it are the readout, the twelve of the next ring the digits (twelve o'clock is 0, clockwise, a clock's own places), the eighteen of the ring after the operators.
//! - **The squish.** A point z of the unit disc (as a complex number) lies at z · (C + D · Re(z⁶)) of the grid: a polynomial, so smooth at every order everywhere, with no angle changed. Re(z⁶) is r⁶ · cos 6θ, the lowest term with a hexagon's symmetry that is smooth at the middle: nothing near the readout, and at the rim it carries the circle C + D out toward the grid's six corners and C − D toward its sides, so the corner keys and the side keys come out near the same size.
//! - **The rim.** A key of the outer ring has no neighbour beyond it, so it runs to the circle: the grid's cells past the third ring belong to the nearest key of the third.
//! - Nothing here draws: dial.rs paints and hits thru these, and the host's tests run them.

/// The squish: the disc's radius in cell widths, and how far the six corners are carried out (and the sides in) at the rim.
pub const C: f32 = 3. + 1. / (1 << 2) as f32;
pub const D: f32 = 1. / (1 << 2) as f32;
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
    let s = six(x, y);
    let across = C + D * s;
    let along = C + 7. * D * s;
    (x * across, y * across, f32::sqrt(along * across))
}

/// The disc's point for a point of the grid other than the middle: Newton's steps along the radius, on which the squish is r · (C + D·k·r⁶) with k the direction's cos 6θ.
pub fn unwarp(qx: f32, qy: f32) -> (f32, f32) {
    let big = f32::sqrt(qx * qx + qy * qy);
    let (ux, uy) = (qx / big, qy / big);
    let k = D * six(ux, uy);
    let mut r = big / C;
    for _ in 0..1 << 3 {
        let r6 = r * r * r * r * r * r;
        r -= (r * (C + k * r6) - big) / (C + 7. * k * r6);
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

/// The key holding a point of the grid: the cell whose middle is nearest, and past the third ring the nearest cell of the third (the disc reaches C + D = 3.5 widths and the fifth ring begins at 3.75, so only the fourth is ever met).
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
