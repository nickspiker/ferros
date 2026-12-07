//! The calendar puck's face (PUCKS.md "The calendar puck"; owner, 2026-12-06: "Calendar. ideas?", then "so today is at the bottom and the biggest wedge? And I presume we just do lines every day and line the weeks up so we get seven segments? Thicker lines for months or coloured?", and "That" to today outermost), drawn per pixel into the square as the tide's face is.
//!
//! - **A spiral, not a grid.** Time runs along an Archimedean spiral, one turn a week, winding outward with time: today's wedge is the outermost and the widest and sits at the bottom, the past spirals inward a turn a week, and the week ahead continues outward past today where the rim cuts it, so tomorrow shows as a band growing off the edge and a week out nothing is left.
//!   `TURNS_LOG2` turns of the past fill the circle from the hole in the middle to the rim.
//! - **Seven rays.** A day's boundary is a ray, and with a turn a week the same seven rays serve every turn, so the weekdays line up by construction. Hairlines, the C¹ edge, the neutral grey and opacity the tide's hour lines use; a ray stops at the hole.
//! - **Months thicker, not coloured.** The ray's segment where a month begins is twice as wide and twice as opaque (as the tide draws local midnight), a year's twice that again. Colour is kept for what means something.
//! - **Light on the days.** Each wedge is coloured by the sky at its moment, as the tide's sky is: the sun up lights the red and the green, the moon up the blue (yellow day, white day with the moon up, blue moonlit night, black night), so the daylight is a lighter sector of the wedge from sunrise to sunset, and the wedges brighten across the year. No place yet: black.
//! - **The spiral's line** between the turns, a hairline the same grey, and the hole's edge the innermost.
//! - **Now** is a radial mark in today's wedge, white with black edges as the tide's now bar.
//! - **The hole** holds today's day of the month large and the month's number above it, in the person's base, in white on black (a face writes no human word: numbers, and the civil ones, since other people's dates must match).
//! - **Events** come later (the identity space); this face is the frame they go on.
//!
//! Compositing is front to back with `under` alone: the numbers first, then the now mark, the rays, the spiral's line, and the sky under all of it.

use alloc::vec;
use alloc::vec::Vec;
use ferros_glyphs::Glyphs;
use ferros_puck::draw::edge;
use ferros_puck::fmt;
use ferros_puck::square::{cover, under};
use ferros_sky::{Body, Place, DAY, EAGLE_EPOCH_UNIX_SECS, SUNRISE};
use libm::{atan2f, ceilf, floor, sqrtf, tanhf};

/// What the face is drawn from.
pub struct Chart {
    /// Now, Eagle seconds.
    pub now: f64,
    /// The zone's offset the days are cut by (seconds east, ferros_sys::zone) and the person's base.
    pub zone: i64,
    pub base: u8,
    /// The place, for the sky on the wedges; none, black wedges.
    pub place: Option<Place>,
}

const WEEK: f64 = 7. * DAY;
/// Turns of the past from the hole to the rim: 2^2 weeks, a month, with the week ahead growing off the rim past them.
const TURNS_LOG2: i32 = 2;
/// The hole in the middle, as a share of the radius: 2^-2.
const HOLE_LOG2: i32 = 2;
/// The sky's samples: one per 2^10 s (17 minutes) over the weeks the face shows, the altitude linear between them, so a sunrise lands within its minute on the outer turn.
const SAMPLE_LOG2: i32 = 10;
/// Today's wedge straddles the bottom: its end ray is a half wedge past the bottom (clockwise), π + π / 7.
const WEDGE: f32 = core::f32::consts::TAU / 7.;

// The palette, the tide's: linear light (R, G, B), as gamma-2 codes once drawn.
const SKY_SUN: [f32; 3] = [1., 1., 0.];
const SKY_MOON: [f32; 3] = [0., 0., 1.];
/// The lines' grey and opacities: the code range's middle, a day's ray at 2^-2, a month's at 2^-1, a year's at 1; the spiral's line a day's.
const LINE_CODE: f32 = 0.5;
const DAY_ALPHA_LOG2: i32 = 2;
const MONTH_ALPHA_LOG2: i32 = 1;

/// A line's width: 2^-9 of the diameter (the tide's hair).
fn hair(d: usize) -> f32 {
    d as f32 * (1. / (1 << 9) as f32)
}

/// The coverage of the band [a, b] at the point c, by the C¹ edge on each side.
#[inline]
fn band(c: f32, a: f32, b: f32) -> f32 {
    edge(c - b) - edge(c - a)
}

/// Darkness of a gamma-2 code s (white at 1): its g2t code 2^16·tanh(s), complemented (ferros_puck::square's `dark`).
#[inline]
fn dark(s: f32) -> u64 {
    65535 - (tanhf(s) * 65536.) as u64
}
/// Gamma-2 codes as an opaque G2t16 pixel.
#[inline]
fn opaque(s: [f32; 3]) -> u64 {
    0xFFFF << 48 | dark(s[0]) << 32 | dark(s[1]) << 16 | dark(s[2])
}

/// The local midnight at or before Eagle second t, in the zone.
fn midnight_before(t: f64, zone: i64) -> f64 {
    let local = t + (EAGLE_EPOCH_UNIX_SECS + zone) as f64;
    t - (local - floor(local / DAY) * DAY)
}

/// The local day's number (days since 1970-01-01 in the zone) at Eagle second t.
fn day_of(t: f64, zone: i64) -> i64 {
    floor((t + (EAGLE_EPOCH_UNIX_SECS + zone) as f64) / DAY) as i64
}

/// The civil date of day number z (days since 1970-01-01): (year, month 1 to 12, day 1 to 31), by the proleptic Gregorian calendar's 400-year eras (Howard Hinnant's days-to-civil).
pub fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

/// The sky's samples over the face's weeks: the sun's and the moon's altitudes on a 2^SAMPLE_LOG2 s grid from `first`.
struct Sky {
    first: f64,
    sun: Vec<f32>,
    moon: Vec<f32>,
}

impl Sky {
    fn build(place: Place, from: f64, to: f64) -> Sky {
        let step = (1u64 << SAMPLE_LOG2) as f64;
        let first = floor(from / step) * step;
        let n = ((to - first) / step) as usize + 2;
        let (mut sun, mut moon) = (vec![0f32; n], vec![0f32; n]);
        for i in 0..n {
            let t = first + i as f64 * step;
            sun[i] = ferros_sky::altitude(Body::Sun, t, place) as f32;
            moon[i] = ferros_sky::altitude(Body::Moon, t, place) as f32;
        }
        Sky { first, sun, moon }
    }
    /// The sky's colour at t (within the samples' span by construction: the face asks only for its own weeks), linear light.
    fn at(&self, t: f64) -> [f32; 3] {
        let u = (t - self.first) * (1. / (1u64 << SAMPLE_LOG2) as f64);
        let i = u as usize;
        let a = (u - i as f64) as f32;
        let sun = self.sun[i] * (1. - a) + self.sun[i + 1] * a;
        let moon = self.moon[i] * (1. - a) + self.moon[i + 1] * a;
        let (su, mu) = (if sun > SUNRISE as f32 { 1. } else { 0. }, if moon > 0. { 1. } else { 0. });
        core::array::from_fn(|k| su * SKY_SUN[k] + mu * SKY_MOON[k])
    }
}

/// The spiral's geometry for a face of radius r: today's end ray's angle, the hole's radius, a turn's radial thickness.
struct Spiral {
    today_end: f64,
    r: f32,
    hole: f32,
    thick: f32,
}

impl Spiral {
    fn new(now: f64, zone: i64, d: usize) -> Spiral {
        let r = d as f32 * 0.5;
        let hole = r * (1. / (1 << HOLE_LOG2) as f32);
        Spiral { today_end: midnight_before(now, zone) + DAY, r, hole, thick: (r - hole) * (1. / (1 << TURNS_LOG2) as f32) }
    }
    /// The angle of time t, clockwise from the top: today's end at π + π / 7, a turn a week.
    fn angle(&self, t: f64) -> f32 {
        core::f32::consts::PI + 0.5 * WEDGE + ((t - self.today_end) / WEEK) as f32 * core::f32::consts::TAU
    }
    /// The time whose turn passes just outside the point at radius `rho` and angle `theta` (clockwise from the top), and the point's place across that turn's band (0 at its inner edge, 1 at its outer): the wedge the point is in.
    /// None in the hole.
    fn at(&self, rho: f32, theta: f32) -> Option<(f64, f32)> {
        if rho < self.hole {
            return None;
        }
        // Turns back from today's end to this angle, in (−1, 0].
        let v = (theta - (core::f32::consts::PI + 0.5 * WEDGE)) / core::f32::consts::TAU;
        let s = v - ceilf(v);
        // The least whole turn m with the spiral at s + m turns outside rho: r + (s + m)·thick ≥ rho.
        let m = ceilf((rho - self.r) / self.thick - s);
        let t = self.today_end + ((s + m) as f64) * WEEK;
        let outer = self.r + (s + m) * self.thick;
        Some((t, 1. - (outer - rho) / self.thick))
    }
}

/// Draw the face into `px` (`d` a side, cleared) at the view's turn.
pub fn paint(px: &mut [u64], d: usize, (tc, ts): (f32, f32), c: &Chart, glyphs: &mut Glyphs) {
    let r = d as f32 * 0.5;
    let hair = hair(d);
    let sp = Spiral::new(c.now, c.zone, d);
    let turns = (1u64 << TURNS_LOG2) as f64;
    // The moments the pixels ask for: a point's turn is within one turn past the rim's own (rho ≤ r + 1, so s + m < 1 + 1 / thick) and no further back than the hole's (s + m ≥ −turns); the samples reach a week past either.
    let sky = c.place.map(|p| Sky::build(p, sp.today_end - (turns + 1.) * WEEK, sp.today_end + 2. * WEEK));
    let today = day_of(c.now, c.zone);
    let (_, month, day) = civil(today);

    // Face point to the square's pixels, and back.
    let to_square = |fx: f32, fy: f32| (r + (fx - r) * tc - (fy - r) * ts, r + (fx - r) * ts + (fy - r) * tc);
    let to_face = |sx: f32, sy: f32| {
        let (dx, dy) = (sx - r, sy - r);
        (r + dx * tc + dy * ts, r + dy * tc - dx * ts)
    };

    // The numbers in the hole, white: the day at 2^-1 of the hole's diameter, the month at half that above it.
    let (white, black, grey) = (opaque([1.; 3]), opaque([0.; 3]), opaque([LINE_CODE; 3]));
    let em = sp.hole;
    let mut b = [0u8; fmt::OUT];
    let day_s = fmt::number((day as i64) << 16, 0, 0, c.base, &mut b);
    let mut b2 = [0u8; fmt::OUT];
    let month_s = fmt::number((month as i64) << 16, 0, 0, c.base, &mut b2);
    let dd = d as i64;
    for (s, size, cy) in [(day_s, em, r + em * 0.25), (month_s, em * 0.5, r - em * 0.5)] {
        let tw = glyphs.width(s, size);
        // The baseline's start in the words' own frame, (−width/2, +0.36 em) from their centre, turned onto the square (ferros_puck::square::words).
        let (fx, fy) = (-tw * 0.5, size * 0.36);
        let (cx, cy) = to_square(r, cy);
        glyphs.cover(s, cx + tc * fx - ts * fy, cy + ts * fx + tc * fy, size, (tc, ts), |x, y, a| {
            // WHY the bounds: a glyph's pixels come from its outline, and a turned run near the hole's edge can reach a pixel past the square.
            if x >= 0 && y >= 0 && x < dd && y < dd {
                let i = y as usize * d + x as usize;
                px[i] = under(px[i], cover(white, a));
            }
        });
    }

    // Every pixel: the now mark, the rays, the spiral's line, the sky.
    let (da, ma) = (1. / (1 << DAY_ALPHA_LOG2) as f32, 1. / (1 << MONTH_ALPHA_LOG2) as f32);
    let now_angle = sp.angle(c.now);
    let a16 = |v: f32| (v * 65535.) as u32;
    for y in 0..d {
        for x in 0..d {
            let i = y * d + x;
            if px[i] >> 48 == 0xFFFF {
                continue;
            }
            let (gx, gy) = to_face(x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (gx - r, gy - r);
            let rho = sqrtf(dx * dx + dy * dy);
            // Past the rim the display trims it: nothing drawn.
            if rho > r + 1. {
                continue;
            }
            let mut acc = px[i];
            let theta = {
                let a = atan2f(dx, -dy);
                if a < 0. { a + core::f32::consts::TAU } else { a }
            };
            let Some((t, p)) = sp.at(rho, theta) else {
                // The hole: black under the numbers, its edge the spiral's innermost line.
                let cov = band(rho, sp.hole - 0.5 * hair, sp.hole + 0.5 * hair);
                if cov > 0. {
                    acc = under(acc, cover(grey, a16(cov * da)));
                }
                px[i] = under(acc, black);
                continue;
            };
            let day_here = day_of(t, c.zone);
            // The now mark in today's wedge: a hair of white in a band of black three hairs wide, one layer.
            if day_here == today {
                let s = rho * (theta - now_angle);
                let (cw, cb) = (band(s, -0.5 * hair, 0.5 * hair), band(s, -1.5 * hair, 1.5 * hair));
                if cb > 0. {
                    acc = under(acc, cover(white, a16(cw)) + cover(black, a16(cb - cw)));
                }
            }
            // The nearest ray: the day boundary it marks on this turn, a month's or a year's thicker and stronger.
            let v = (theta - (core::f32::consts::PI + 0.5 * WEDGE)) / WEDGE;
            let delta = (v - libm::roundf(v)) * WEDGE;
            let t_ray = t - (delta / core::f32::consts::TAU) as f64 * WEEK;
            let (_, m_ray, d_ray) = civil(day_of(t_ray + 0.5 * DAY, c.zone));
            let (w, alpha) = if d_ray == 1 { if m_ray == 1 { (4., 1.) } else { (2., ma) } } else { (1., da) };
            let cov = band(rho * delta, -0.5 * w * hair, 0.5 * w * hair) * alpha;
            if cov > 0. {
                acc = under(acc, cover(grey, a16(cov)));
            }
            // The spiral's line: this band's inner and outer edges.
            let (inner, outer) = ((1. - p) * sp.thick, p * sp.thick);
            let cov = (band(inner, -0.5 * hair, 0.5 * hair) + band(outer, -0.5 * hair, 0.5 * hair)) * da;
            if cov > 0. {
                acc = under(acc, cover(grey, a16(cov)));
            }
            // The sky at this moment, opaque.
            let s = match &sky {
                Some(k) => k.at(t),
                None => [0.; 3],
            };
            px[i] = under(acc, opaque(core::array::from_fn(|k| sqrtf(s[k]))));
        }
    }
}

/// When the face next changes (Eagle seconds): now's mark moving half a pixel along the rim, or the day turning over, whichever is first.
pub fn deadline(c: &Chart, d: usize) -> f64 {
    let r = d as f64 * 0.5;
    let half_px = 0.5 * WEEK / (core::f64::consts::TAU * r);
    let midnight = midnight_before(c.now, c.zone) + DAY;
    let a = c.now + half_px;
    if a < midnight { a } else { midnight }
}
