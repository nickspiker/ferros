//! Where the system's controls stand on the glass: the display's own solves, restated (payloads/display/src/main.rs `GlassOutline`, `corner_layout`, `chrome_rows`, `dash_row`; quick.rs `layout`, `middle`, `chain`, `root`, `rows`; ferros_sys `active_circle`).
//! - **What is the device's**: every equation here, and fluor's corner parameters (`fluor::paint::edge::glass_corner_params`, called), so the glass has its big corners top left and bottom right and its small ones at the other two.
//! - **What is this file's**: the panel's facts. The display reads husky's from ferros_sys (the camera hole measured on its glass, the glass's corner radius tuned on it); a canvas is husky's camera on a Glyph's glass, so the hole and the cutout are husky's times the canvas's width over husky's 1344 columns, and the glass's corner radius is the Glyph's, a share of its width.
//!   The glass's height is the canvas's own: the Glyph's is twice its width (owner, 2026-12-16: "Screen should be 2:1 on the actual glyph"), which the page sets and nothing here assumes.
//! The hairline and a circle's rim stay one pixel, as on the device: they are a pixel's own antialiasing, whatever the pixel's size.

/// husky's panel columns, which its measured facts are in.
const HUSKY_W: f32 = 1344.;
/// husky's camera hole, the knockout's centre and radius (ferros_sys `CUTOUT_HOLE`).
const HUSKY_HOLE: (f32, f32, f32) = (671.5, 75.0, 43.5610);
/// The bottom of husky's camera cutout (ferros_sys `CUTOUT_BOTTOM`).
const HUSKY_CUTOUT_BOTTOM: f32 = 118.5610;
/// husky's glass corner radius (display main.rs `GLASS_RADIUS`), which the device's solved values are checked against.
#[cfg(test)]
const HUSKY_GLASS_RADIUS: f32 = 80.5;
/// The Glyph's glass corner radius: the glass's width over this, a twelfth, which on a glass twice as tall as wide is a 24th of its height (owner, 2026-12-16, of husky's 80.5 in 1344, about a 17th: "it feels a smidge too small of a radius at the moment"; the twelfth is this file's pick for him to judge, 112 of 1344 columns).
const GLASS_PART: f32 = 14.;

/// The edge's hairline, in pixels: the outermost pixel of the glass (display main.rs `EDGE_HAIRLINE`).
pub const EDGE_HAIRLINE: f32 = 1.;
/// A console circle's rim past its radius, its antialiasing (display main.rs `CIRCLE_RIM`).
pub const CIRCLE_RIM: f32 = 1.;

/// The panel's facts at a canvas's size.
#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub w: usize,
    pub h: usize,
    /// The camera hole's knockout: centre and radius, pixels.
    pub hole: (f32, f32, f32),
    pub cutout_bottom: f32,
    pub glass_radius: f32,
}

impl Panel {
    pub fn new(w: usize, h: usize) -> Panel {
        let s = w as f32 / HUSKY_W;
        Panel { w, h, hole: (HUSKY_HOLE.0 * s, HUSKY_HOLE.1 * s, HUSKY_HOLE.2 * s), cutout_bottom: HUSKY_CUTOUT_BOTTOM * s, glass_radius: w as f32 / GLASS_PART }
    }

    /// husky's own panel at a canvas's size, its glass radius with the rest.
    #[cfg(test)]
    pub fn husky(w: usize, h: usize) -> Panel {
        Panel { glass_radius: HUSKY_GLASS_RADIUS * w as f32 / HUSKY_W, ..Panel::new(w, h) }
    }

    /// The circle an app lives in (ferros_sys `active_circle`): tangent to the bottom of the camera cutout and to the bottom of the screen, centred.
    pub fn circle(&self) -> (f32, f32, f32) {
        let r = (self.h as f32 - self.cutout_bottom) * 0.5;
        (self.w as f32 * 0.5, self.cutout_bottom + r, r)
    }

    /// How many rows at the top and at the bottom reach outside the app's circle (display main.rs `chrome_rows`).
    pub fn chrome_rows(&self) -> (usize, usize) {
        let (cx, cy, r) = self.circle();
        let half = libm::sqrtf(r * r - cx * cx);
        ((cy - half) as usize + 3, (self.h as f32 - (cy + half)) as usize + 3)
    }
}

/// What a corner's circle is (display main.rs `Corner`, the ones a layout holds).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corner {
    Clock,
    Cellular,
    Wifi,
    Bluetooth,
    Nfc,
    Gps,
    Usb,
    Battery,
    Deck,
    Back,
    Spare,
}

/// A corner's radio in the facts' order (display main.rs `radio_of`): cellular, WiFi, Bluetooth, NFC, GPS, USB.
pub fn radio_of(what: Corner) -> Option<usize> {
    match what {
        Corner::Cellular => Some(0),
        Corner::Wifi => Some(1),
        Corner::Bluetooth => Some(2),
        Corner::Nfc => Some(3),
        Corner::Gps => Some(4),
        Corner::Usb => Some(5),
        _ => None,
    }
}

/// The polyline's segments a corner (display main.rs `GLASS_SEGS`), and the segments a run of `boxes` (`GLASS_RUN`).
const GLASS_SEGS: usize = 1 << 9;
const GLASS_RUN: usize = 1 << 4;

/// The glass's own outline, exact (display main.rs `GlassOutline`): fluor's corners, superellipses ((R − a)/R)^n + ((R − b)/R)^n = 1 with a and b the distances in from the corner's two edges, R the big radius at the top-left and bottom-right and the small at the other two, each a polyline, joined by the screen's straight edges.
pub struct GlassOutline {
    w: f32,
    h: f32,
    /// Radii: top-left, top-right, bottom-left, bottom-right.
    pub r: [f32; 4],
    pub n: f32,
    pts: [Vec<(f32, f32)>; 4],
    boxes: [Vec<(f32, f32, f32, f32)>; 4],
}

impl GlassOutline {
    pub fn new(p: &Panel) -> GlassOutline {
        let (rs, rb, n) = fluor::paint::edge::glass_corner_params(p.glass_radius, p.w as f32, p.h as f32);
        let (w, h) = (p.w as f32, p.h as f32);
        let r = [rb, rs, rs, rb];
        let nf = n as f32;
        let mk = |k: usize| -> Vec<(f32, f32)> {
            let rr = r[k];
            (0..=GLASS_SEGS)
                .map(|i| {
                    // The cosine as the sine of the mirrored step, so both ends are exact (the display's note: cosf(π/2) in f32 is a hair under 0, and its fractional power a NaN).
                    let step = core::f32::consts::FRAC_PI_2 / GLASS_SEGS as f32;
                    let (s, c) = (libm::sinf(i as f32 * step), libm::sinf((GLASS_SEGS - i) as f32 * step));
                    let a = rr * (1. - libm::powf(c, 2. / nf));
                    let b = rr * (1. - libm::powf(s, 2. / nf));
                    match k {
                        0 => (a, b),
                        1 => (w - a, b),
                        2 => (a, h - b),
                        _ => (w - a, h - b),
                    }
                })
                .collect()
        };
        let pts = [mk(0), mk(1), mk(2), mk(3)];
        let boxes = core::array::from_fn(|k| {
            let p: &Vec<(f32, f32)> = &pts[k];
            (0..GLASS_SEGS / GLASS_RUN)
                .map(|j| {
                    let run = &p[j * GLASS_RUN..=(j + 1) * GLASS_RUN];
                    // The run's bounding box: the least and the most of its points, which is what a box is.
                    run.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)))
                })
                .collect()
        });
        GlassOutline { w, h, r, n: nf, pts, boxes }
    }

    /// The signed distance from a point to the outline: positive inside the glass, negative outside (display main.rs `GlassOutline::dist`, as it is there).
    /// Every `min` here is the nearest of several distances, the distance's own definition, and the two tests on `t` hold a projection to its segment's ends, the segment's definition.
    pub fn dist(&self, x: f32, y: f32) -> f32 {
        let (w, h) = (self.w, self.h);
        let mut outside = x < 0. || y < 0. || x > w || y > h;
        let mut d = f32::MAX;
        if x >= self.r[0] && x <= w - self.r[1] {
            d = d.min(y.abs());
        }
        if x >= self.r[2] && x <= w - self.r[3] {
            d = d.min((h - y).abs());
        }
        if y >= self.r[0] && y <= h - self.r[2] {
            d = d.min(x.abs());
        }
        if y >= self.r[1] && y <= h - self.r[3] {
            d = d.min((w - x).abs());
        }
        for k in 0..4 {
            let rk = self.r[k];
            let (a, b) = (if k & 1 == 0 { x } else { w - x }, if k < 2 { y } else { h - y });
            if a >= 0. && b >= 0. && a < rk && b < rk && libm::powf((rk - a) / rk, self.n) + libm::powf((rk - b) / rk, self.n) > 1. {
                outside = true;
            }
            let (da, db) = (if a > rk { a - rk } else if a < 0. { -a } else { 0. }, if b > rk { b - rk } else if b < 0. { -b } else { 0. });
            if da * da + db * db >= d * d {
                continue;
            }
            let p = &self.pts[k];
            for (j, &(bx0, by0, bx1, by1)) in self.boxes[k].iter().enumerate() {
                let (ex, ey) = (if x < bx0 { bx0 - x } else if x > bx1 { x - bx1 } else { 0. }, if y < by0 { by0 - y } else if y > by1 { y - by1 } else { 0. });
                if ex * ex + ey * ey >= d * d {
                    continue;
                }
                for i in j * GLASS_RUN..(j + 1) * GLASS_RUN {
                    let (x0, y0) = p[i];
                    let (x1, y1) = p[i + 1];
                    let (dx, dy) = (x1 - x0, y1 - y0);
                    let l2 = dx * dx + dy * dy;
                    // WHY the guard: two points of the polyline can coincide where the curve meets its edge; the segment is then a point, and the divide would be by zero.
                    let t = if l2 > 0. { ((x - x0) * dx + (y - y0) * dy) / l2 } else { 0. };
                    let t = if t < 0. { 0. } else if t > 1. { 1. } else { t };
                    let (ex, ey) = (x0 + t * dx - x, y0 + t * dy - y);
                    d = d.min(libm::sqrtf(ex * ex + ey * ey));
                }
            }
        }
        if outside { -d } else { d }
    }
}

/// The corners' circles (display main.rs `corner_layout`, WINDOWS.md "The corners"): in each corner a middle circle, the largest that fits between the glass's own edge and the app's circle, so tangent to both; and beside it more, each tangent to the glass, the app's circle and the one before.
/// The jobs are the display's: the clock, the battery, USB and GPS top left; cellular, WiFi, NFC and Bluetooth top right; Back bottom left and Deck bottom right, with their spares.
pub fn corners(p: &Panel, outline: &GlassOutline) -> Vec<(f32, f32, f32, Corner)> {
    let (cx, cy, rr) = p.circle();
    let (w, h) = (p.w as f32, p.h as f32);
    let app = |x: f32, y: f32| libm::sqrtf((x - cx) * (x - cx) + (y - cy) * (y - cy)) - rr;
    let glass = |x: f32, y: f32| outline.dist(x, y) - EDGE_HAIRLINE - CIRCLE_RIM;
    let clear = |x: f32, y: f32| {
        let (a, g) = (app(x, y), glass(x, y));
        if a < g { a } else { g }
    };
    let mut out = Vec::new();
    let jobs: [(bool, bool, Corner, Corner, Option<Corner>, &[Corner]); 4] = [
        (true, true, Corner::Clock, Corner::Battery, Some(Corner::Usb), &[Corner::Gps]),
        (false, true, Corner::Cellular, Corner::Wifi, Some(Corner::Nfc), &[Corner::Bluetooth]),
        (true, false, Corner::Back, Corner::Spare, Some(Corner::Spare), &[]),
        (false, false, Corner::Deck, Corner::Spare, Some(Corner::Spare), &[]),
    ];
    for &(left, top, mid_what, hor_what, ver_what, next_whats) in &jobs {
        let strip = if top { cy - libm::sqrtf(rr * rr - cx * cx) } else { h - (cy + libm::sqrtf(rr * rr - cx * cx)) };
        let (xa, xb) = if left { (0., w * 0.5) } else { (w * 0.5, w) };
        let (ya, yb) = if top { (0., strip) } else { (h - strip, h) };
        // The middle circle: a coarse grid, then a shrinking search about the best.
        let (mut bx, mut by, mut br) = (0f32, 0f32, -1f32);
        let step = 4.;
        let mut y = ya + step * 0.5;
        while y < yb {
            let mut x = xa + step * 0.5;
            while x < xb {
                if app(x, y) > br {
                    let c = clear(x, y);
                    if c > br {
                        (bx, by, br) = (x, y, c);
                    }
                }
                x += step;
            }
            y += step;
        }
        let mut st = 2f32;
        while st >= 1. / (1 << 6) as f32 {
            let (cx0, cy0) = (bx, by);
            for j in -2..=2 {
                for i in -2..=2 {
                    let (x, y) = (cx0 + i as f32 * st, cy0 + j as f32 * st);
                    let c = clear(x, y);
                    if c > br {
                        (bx, by, br) = (x, y, c);
                    }
                }
            }
            st *= 0.5;
        }
        out.push((bx, by, br, mid_what));
        // A side circle: its centre on the line as far from the glass as from the app's circle, stepped out from `prev` until its clearance meets that circle's edge.
        let side = |horizontal: bool, prev: (f32, f32, f32), s0: f32| -> Option<(f32, f32, f32)> {
            let dir = if horizontal { if left { 1. } else { -1. } } else if top { 1. } else { -1. };
            let medial = |s: f32| -> (f32, f32) {
                let (mut lo, mut hi) = if horizontal { (if top { 0.5 } else { h - 0.5 }, by) } else { (if left { 0.5 } else { w - 0.5 }, bx) };
                for _ in 0..40 {
                    let mid = (lo + hi) * 0.5;
                    let (x, y) = if horizontal { (s, mid) } else { (mid, s) };
                    if glass(x, y) < app(x, y) { lo = mid } else { hi = mid }
                }
                let m = (lo + hi) * 0.5;
                if horizontal { (s, m) } else { (m, s) }
            };
            let gap = |s: f32| -> f32 {
                let (x, y) = medial(s);
                let c = glass(x, y);
                libm::sqrtf((x - prev.0) * (x - prev.0) + (y - prev.1) * (y - prev.1)) - prev.2 - c
            };
            let (mut a, mut found) = (s0, false);
            let mut s = s0 + 4. * dir;
            for _ in 0..512 {
                if gap(s) >= 0. {
                    found = true;
                    break;
                }
                a = s;
                s += 4. * dir;
            }
            if !found {
                return None;
            }
            let (mut lo, mut hi) = (a, s);
            for _ in 0..32 {
                let mid = (lo + hi) * 0.5;
                if gap(mid) >= 0. { hi = mid } else { lo = mid }
            }
            let (x, y) = medial(hi);
            Some((x, y, glass(x, y)))
        };
        let mid = (bx, by, br);
        let hor = side(true, mid, bx);
        if let Some(c) = hor {
            out.push((c.0, c.1, c.2, hor_what));
        }
        if let (Some(what), Some(c)) = (ver_what, side(false, mid, by)) {
            out.push((c.0, c.1, c.2, what));
        }
        let mut prev = hor;
        for &what in next_whats {
            let Some(c) = prev else { break };
            prev = side(true, c, c.0);
            if let Some(d) = prev {
                out.push((d.0, d.1, d.2, what));
            }
        }
    }
    out
}

/// The quick row's circles (display quick.rs `ITEMS`), left to right.
pub const QUICK_N: usize = 7;
const SIDE: usize = QUICK_N / 2;
/// Bisection steps (display quick.rs `STEPS`, `FINE`).
const STEPS: u32 = 1 << 4;
const FINE: u32 = 1 << 5;

/// The root of an increasing `g` between `lo` (below it) and `hi` (above it), `steps` bisections (display quick.rs `root`).
fn root(g: &dyn Fn(f32) -> f32, mut lo: f32, mut hi: f32, steps: u32) -> f32 {
    for _ in 0..steps {
        let mid = (lo + hi) * 0.5;
        if g(mid) < 0. { lo = mid } else { hi = mid }
    }
    hi
}

/// The middle circle under a floor, centred on the split line x = `m` (display quick.rs `middle`): tangent to the app's circle from inside (its rim taken off) and to the floor from above.
fn middle(app: (f32, f32, f32), floor: f32, m: f32) -> (f32, f32, f32) {
    let (cx, cy, rr) = app;
    let (dx, cyd, k) = ((m - cx) as f64, cy as f64, (rr - CIRCLE_RIM - floor) as f64);
    let y = ((dx * dx + cyd * cyd - k * k) / (2. * (cyd + k))) as f32;
    (m, y, floor - y)
}

/// One side's chain under a floor (display quick.rs `chain`): three circles out from the middle circle, each tangent to the app's circle from inside, to the floor from above, and to the one before.
fn chain(app: (f32, f32, f32), floor: f32, mid: (f32, f32, f32), dir: f32) -> [(f32, f32, f32); SIDE] {
    let (cx, cy, rr) = app;
    let inner = |x: f32, y: f32| rr - CIRCLE_RIM - libm::sqrtf((x - cx) * (x - cx) + (y - cy) * (y - cy));
    let clear = |x: f32, y: f32| {
        let (a, b) = (inner(x, y), floor - y);
        if a < b { a } else { b }
    };
    // The point at column s as far from the arc as from the floor, in closed form and in f64, as the display has it.
    let medial = |s: f32| -> (f32, f32) {
        let (dx, cy, k) = ((s - cx) as f64, cy as f64, (rr - CIRCLE_RIM - floor) as f64);
        (s, ((dx * dx + cy * cy - k * k) / (2. * (cy + k))) as f32)
    };
    let mut out = [(0f32, 0f32, 0f32); SIDE];
    let mut p = mid;
    for c in out.iter_mut() {
        let u = root(
            &|u: f32| {
                let (x, y) = medial(p.0 + dir * u);
                libm::sqrtf((x - p.0) * (x - p.0) + (y - p.1) * (y - p.1)) - p.2 - clear(x, y)
            },
            0.,
            (1 << 2) as f32 * p.2,
            FINE,
        );
        let (x, y) = medial(p.0 + dir * u);
        *c = (x, y, clear(x, y));
        p = *c;
    }
    out
}

/// The quick row's circles at rest, open, and their floor (display quick.rs `layout`): the middle circle tangent to the arc and the floor, a chain either side, the outer pair tangent to the glass's own left and right edges; the split and the floor found by bisection.
pub fn quick(p: &Panel, outline: &GlassOutline) -> ([(f32, f32, f32); QUICK_N], f32) {
    let app = p.circle();
    let (w, cx) = (p.w as f32, app.0);
    let wall = |c: (f32, f32, f32)| outline.dist(c.0, c.1) - EDGE_HAIRLINE - CIRCLE_RIM - c.2;
    let reach = w * 0.5;
    let ends = |floor: f32, m: f32| {
        let mid = middle(app, floor, m);
        (wall(chain(app, floor, mid, -1.)[SIDE - 1]), wall(chain(app, floor, mid, 1.)[SIDE - 1]))
    };
    let split = |floor: f32| -> (f32, f32) {
        let m = root(
            &|m: f32| {
                let (l, r) = ends(floor, m);
                l - r
            },
            cx - w * 0.125,
            cx + w * 0.125,
            STEPS,
        );
        (m, ends(floor, m).1)
    };
    let top = app.1 - app.2;
    let floor = root(&|f: f32| -split(f).1, top + w * (1. / (1 << 5) as f32), top + reach, STEPS);
    let m = split(floor).0;
    let mid = middle(app, floor, m);
    let (left, right) = (chain(app, floor, mid, -1.), chain(app, floor, mid, 1.));
    let mut out = [(0f32, 0f32, 0f32); QUICK_N];
    out[SIDE] = mid;
    for k in 0..SIDE {
        out[SIDE + 1 + k] = right[k];
        out[SIDE - 1 - k] = left[k];
    }
    (out, floor)
}

/// What a pixel outside the app's circle at the top belongs to (display main.rs `dash_row`, hit.rs `bars_row`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    /// A console circle: its place in the layout.
    Circle(usize),
    /// The camera's, from which alone the quick row opens.
    Doorway,
}

/// The dash's zone at a point (display main.rs `dash_row`): inside a console circle, that circle; else the nearest centre by dx² + dy², the camera hole's one of them (the doorway).
pub fn dash(p: &Panel, circles: &[(f32, f32, f32, Corner)], x: f32, y: f32) -> Zone {
    let d2 = |cx: f32, cy: f32| (x - cx) * (x - cx) + (y - cy) * (y - cy);
    let tops = || circles.iter().enumerate().filter(|(_, c)| c.1 < p.h as f32 * 0.5 && !matches!(c.3, Corner::Spare | Corner::Deck | Corner::Back));
    if let Some((i, _)) = tops().find(|(_, c)| d2(c.0, c.1) <= c.2 * c.2) {
        return Zone::Circle(i);
    }
    let door = (d2(p.hole.0, p.hole.1), Zone::Doorway);
    tops().map(|(i, c)| (d2(c.0, c.1), Zone::Circle(i))).fold(door, |a, b| if b.0 < a.0 { b } else { a }).1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// husky's own size: the quick row as docs/QUICK.md has it solved, to a pixel.
    #[test]
    fn the_quick_row_is_the_devices() {
        let p = Panel::husky(1344, 2992);
        let o = GlassOutline::new(&p);
        let (row, floor) = quick(&p, &o);
        assert!((floor - 383.).abs() < 1.5, "floor {floor}");
        let want = [(64., 322., 61.), (213., 292., 91.), (422., 263., 120.), (674., 251., 132.), (925., 264., 120.), (1133., 292., 91.), (1281., 323., 61.)];
        for (k, (g, w)) in row.iter().zip(want).enumerate() {
            // The document's values are the device's log, floored whole pixels.
            assert!((g.0 - w.0 as f32 - 0.5).abs() < 1.5 && (g.1 - w.1 as f32 - 0.5).abs() < 1.5 && (g.2 - w.2 as f32 - 0.5).abs() < 1.5, "circle {k}: {g:?} against {w:?}");
        }
    }

    /// The glass's corners: big top left and bottom right, the other two half of them.
    #[test]
    fn the_big_corners_are_twice_the_small() {
        let o = GlassOutline::new(&Panel::new(1344, 2992));
        assert_eq!(o.r[0], o.r[3]);
        assert_eq!(o.r[1], o.r[2]);
        assert_eq!(o.r[0], o.r[1] * 2.);
    }

    /// The corners' circles: every one inside the glass by its hairline and rim, outside the app's circle, and the eight of the console and the two of the helm among them.
    #[test]
    fn the_corner_circles_touch_the_app_circle_inside_the_glass() {
        // husky's panel at two sizes, and the Glyph's glass, twice as tall as wide, at two.
        for (w, h, glyph) in [(1344, 2992, false), (672, 1496, false), (1344, 2688, true), (600, 1200, true)] {
            let p = if glyph { Panel::new(w, h) } else { Panel::husky(w, h) };
            let o = GlassOutline::new(&p);
            let cs = corners(&p, &o);
            let (cx, cy, rr) = p.circle();
            for what in [Corner::Clock, Corner::Battery, Corner::Usb, Corner::Gps, Corner::Cellular, Corner::Wifi, Corner::Nfc, Corner::Bluetooth, Corner::Deck, Corner::Back] {
                assert!(cs.iter().any(|c| c.3 == what), "{w} x {h}: no {what:?}");
            }
            for &(x, y, r, what) in &cs {
                let app = libm::sqrtf((x - cx) * (x - cx) + (y - cy) * (y - cy)) - rr - r;
                let glass = o.dist(x, y) - EDGE_HAIRLINE - CIRCLE_RIM - r;
                assert!(app.abs() < 0.25, "{w} x {h}: {what:?} is {app} from the app's circle");
                assert!(glass > -0.25, "{w} x {h}: {what:?} is {glass} into the glass's edge");
                assert!(r > 0.);
            }
        }
    }
}
