//! The calendar puck's face (PUCKS.md "The calendar puck"; owner, 2026-12-06: "Calendar. ideas?", then "so today is at the bottom and the biggest wedge? And I presume we just do lines every day and line the weeks up so we get seven segments? Thicker lines for months or coloured?", and "That" to today outermost), drawn per pixel into the square as the tide's face is.
//!
//! - **A spiral, not a grid.** Time runs along an Archimedean spiral, one turn a week, winding inward with time (owner, 2026-12-08: "pretty sure the inside is the past and should be the future"), anchored on now: now is at the rim straight down from the centre, and the whole spiral turns with time, a turn a week, counterclockwise so the days read left to right along the bottom, so the now mark stands still and vertical (owner, the same day: "Need the white now line to be perfectly vertical so the whole thing smoothly rotates"). Today's wedge is the outermost, straddling the now mark; the month ahead spirals inward a turn a week to the hole; the week behind lies along the rim outside the spiral's first turn, the hours since midnight and yesterday under the ring, thinning to nothing a turn back.
//!   `TURNS_LOG2` turns ahead fill the circle from the rim to the hole in the middle.
//! - **Seven rays.** A day's boundary is a ray, and with a turn a week the same seven rays serve every turn, so the weekdays line up by construction. Hairlines, the C¹ edge, the neutral grey and opacity the tide's hour lines use; a ray stops at the hole.
//! - **Months thicker, not coloured.** The ray's segment where a month begins is twice as wide and twice as opaque (as the tide draws local midnight), a year's twice that again. Colour is kept for what means something.
//! - **Light on the days.** Each wedge is coloured by the sky at its moment, as the tide's sky is: the sun up lights the red and the green, the moon up the blue (yellow day, white day with the moon up, blue moonlit night, black night), so the daylight is a lighter sector of the wedge from sunrise to sunset, and the wedges brighten across the year. No place yet: black.
//! - **The spiral's line** between the turns, a hairline the same grey, and the hole's edge the innermost.
//! - **Now** is the vertical mark at the bottom, from the outermost band's inner edge to the rim, white with black edges as the tide's now bar; the face turns under it.
//! - **The hole** holds today's day of the month large, in the person's base, and the month above it as the clock corner writes it: its dozenal digit (from Zil) in base twelve, its three letters otherwise, in white on black.
//! - **The names round the outside** (owner, 2026-12-08: "We should be able to curve each letter and wrap day names around the outside so we leave a smidgle of margin, then throw some dates and month names around"): a ring outside the spiral's rim, black, a margin of 2^-5 of the radius inside the circle's edge and the same inside it against the spiral, holds the seven day names, each curved round its wedge's angle letter by letter, every letter turned to the tangent where it stands (`arc`). Full names where the widest fits its wedge's arc with an em to spare, else the three-letter ones, the same cut for all seven.
//! - **The dates** on the wedges: each wedge of the month ahead and of the week behind carries its day of the month, curved along the middle of its turn's band, in the person's base; the wedge where a month begins carries the month's name after the date ("1 December", or "1 Dec" where the full name does not fit its arc, or the date alone on the tightest inner turn). Each glyph flips the sky under it (as the tide's times do), so a date reads on the day and on the night alike.
//! - **One orientation, as a bezel's**: every letter is on its arc, turned to the tangent with its top toward the centre, reading counterclockwise (owner, 2026-12-08: "Uniformity looks def better"; "flip both"), so the lettering is upright at the bottom (now, today, the days beside it) and upside down at the top, a half week out, and the face turns under the now mark with nothing ever flipping; the names' ring turns with the wedges it names. A flip at the horizontal would snap twice a week per name, and a continuous roll between the two orientations has to pass thru a radial stack of letters no ring this thin can hold.
//! - **Words** are English for now (the display's clock corner writes its three-letter days and months in English in every language, 2026-11-10); the names move into ferros_lang's catalog when it has them.
//! - **Events** come later (the identity space); this face is the frame they go on.
//!
//! Compositing is front to back with `under` alone (ferros_puck::square, never Porter-Duff over): the hole's numbers, then its black disc, then the day names and the ring's black under them, then the dates, then the now mark, the rays, the spiral's line, and the sky under all of it; a date that reaches the hole or the ring lands nothing there, so the week behind rolls out under the ring as its band leaves the rim.

use alloc::vec;
use alloc::vec::Vec;
use ferros_glyphs::Glyphs;
use ferros_puck::draw::edge;
use ferros_puck::fmt;
use ferros_puck::square::{cover, under};
use ferros_sky::{Body, Place, DAY, EAGLE_EPOCH_UNIX_SECS, SUNRISE};
use libm::{atan2f, cosf, floor, floorf, sinf, sqrtf, tanhf};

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
/// Turns ahead from the rim to the hole: 2^2 weeks, a month, with the week behind along the rim outside them.
const TURNS_LOG2: i32 = 2;
/// The hole in the middle, as a share of the radius: 2^-2.
const HOLE_LOG2: i32 = 2;
/// The sky's samples: one per 2^10 s (17 minutes) over the weeks the face shows, the altitude linear between them, so a sunrise lands within its minute on the outer turn.
const SAMPLE_LOG2: i32 = 10;
/// Today's wedge straddles the bottom: its end ray is a half wedge past the bottom (clockwise), π + π / 7.
const WEDGE: f32 = core::f32::consts::TAU / 7.;
/// The margin round the names' ring, each side: 2^-5 of the radius.
const MARGIN_LOG2: i32 = 5;
/// The day names' size: 2^-5 + 2^-6 of the diameter (three quarters of the tide's words).
fn names_size(d: usize) -> f32 {
    d as f32 * (1. / (1 << 5) as f32 + 1. / (1 << 6) as f32)
}
/// The spiral's rim: the radius less the names' ring and its two margins.
fn rim(d: usize) -> f32 {
    let r = d as f32 * 0.5;
    r - 2. * r * (1. / (1 << MARGIN_LOG2) as f32) - names_size(d)
}

/// The days from Monday and the months from January, each full and in three letters.
const DAYS: [(&str, &str); 7] = [("Monday", "Mon"), ("Tuesday", "Tue"), ("Wednesday", "Wed"), ("Thursday", "Thu"), ("Friday", "Fri"), ("Saturday", "Sat"), ("Sunday", "Sun")];
const MONTHS: [(&str, &str); 12] = [
    ("January", "Jan"),
    ("February", "Feb"),
    ("March", "Mar"),
    ("April", "Apr"),
    ("May", "May"),
    ("June", "Jun"),
    ("July", "Jul"),
    ("August", "Aug"),
    ("September", "Sep"),
    ("October", "Oct"),
    ("November", "Nov"),
    ("December", "Dec"),
];

/// A label's text, built in place: a date and a month's name at most ("31 September", 12 bytes; a dozenal digit is one byte, G#10 to G#1B).
struct Text {
    b: [u8; 1 << 4],
    n: usize,
}

impl Text {
    fn new() -> Text {
        Text { b: [0; 1 << 4], n: 0 }
    }
    /// A label is a date, a space and a name, 12 bytes at most; a longer one is a bug in the tables and panics here.
    fn push(&mut self, s: &str) -> &mut Text {
        self.b[self.n..self.n + s.len()].copy_from_slice(s.as_bytes());
        self.n += s.len();
        self
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// Words along an arc of the face: the run centred on the angle `theta` (clockwise from the top, face frame) at radius `rho`, each letter on the arc and turned to the tangent where it stands with its top toward the centre, reading counterclockwise, the whole turned by the view onto the square.
/// One orientation for the whole face, as a bezel's (owner, 2026-12-08: "Uniformity looks def better", then, on tops outward, "no no no, flip both. you had it right": tops inward, upright at the bottom where now, today and the days beside it are, upside down at the top a half week out): the face turns a turn a week under the now mark at the bottom, and a run that flipped at the horizontal would snap twice a week, while any continuous roll from one orientation to the other has to pass thru a radial stack of letters, which no ring this thin can hold (tried the same day).
/// `put` gets each covered square pixel and its coverage, Q16.
fn arc(glyphs: &mut Glyphs, s: &str, size: f32, rho: f32, theta: f32, r: f32, (tc, ts): (f32, f32), mut put: impl FnMut(i64, i64, u32)) {
    let mut x = -glyphs.width(s, size) * 0.5;
    let mut b = [0u8; 4];
    for ch in s.chars() {
        let cs = ch.encode_utf8(&mut b);
        let w = glyphs.width(cs, size);
        let phi = theta - (x + 0.5 * w) / rho;
        let (lc, ls) = (-cosf(phi), -sinf(phi));
        // The letter's centre on the face, then on the square; its turn the tangent's, then the view's.
        let (fx, fy) = (r + rho * sinf(phi), r - rho * cosf(phi));
        let (cx, cy) = (r + (fx - r) * tc - (fy - r) * ts, r + (fx - r) * ts + (fy - r) * tc);
        let turn = (tc * lc - ts * ls, ts * lc + tc * ls);
        // The baseline's start in the letter's own frame, (−width/2, +0.36 em) from its centre (ferros_puck::square::words).
        let (ox, oy) = (-w * 0.5, size * 0.36);
        glyphs.cover(cs, cx + turn.0 * ox - turn.1 * oy, cy + turn.1 * ox + turn.0 * oy, size, turn, &mut put);
        x += w;
    }
}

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

/// The spiral's geometry for a face of diameter d: now (the spiral is anchored on it: the rim at the bottom, so the whole spiral turns with time and the now mark stands still), today's start (local midnight, the rays' phase), its rim `r` (inside the names' ring), the hole's radius, a turn's radial thickness.
struct Spiral {
    now: f64,
    today_start: f64,
    r: f32,
    hole: f32,
    thick: f32,
}

impl Spiral {
    fn new(now: f64, zone: i64, d: usize) -> Spiral {
        let r = rim(d);
        let hole = d as f32 * 0.5 * (1. / (1 << HOLE_LOG2) as f32);
        Spiral { now, today_start: midnight_before(now, zone), r, hole, thick: (r - hole) * (1. / (1 << TURNS_LOG2) as f32) }
    }
    /// The radius of the spiral's outer edge at time t: the rim now, a turn's thickness inward a week.
    fn radius(&self, t: f64) -> f32 {
        self.r - ((t - self.now) / WEEK) as f32 * self.thick
    }
    /// The angle of time t, clockwise from the top: now at the bottom, π, a turn a week (owner, 2026-12-08: "Need the white now line to be perfectly vertical so the whole thing smoothly rotates"), time running counterclockwise, so along the bottom the days read left to right as a line of numbers does (owner, 2026-12-09, on tomorrow to the left of today: "do people count 9 8 7 6 5 4 3 2 1 0 generally or is it 0 1 2 3 4 5").
    fn angle(&self, t: f64) -> f32 {
        core::f32::consts::PI - ((t - self.now) / WEEK) as f32 * core::f32::consts::TAU
    }
    /// The time whose turn passes just outside the point at radius `rho` and angle `theta` (clockwise from the top), and the point's place across that turn's band (0 at its inner edge, 1 at its outer): the wedge the point is in.
    /// Between the rim and the spiral's first turn the band is the week behind now, cut by the rim.
    /// None in the hole.
    fn at(&self, rho: f32, theta: f32) -> Option<(f64, f32)> {
        if rho < self.hole {
            return None;
        }
        // Turns on from now to this angle, counterclockwise, in [0, 1).
        let v = (core::f32::consts::PI - theta) / core::f32::consts::TAU;
        let s = v - floorf(v);
        // The greatest whole turn m with the spiral at s + m turns outside rho: r − (s + m)·thick ≥ rho.
        let m = floorf((self.r - rho) / self.thick - s);
        let t = self.now + ((s + m) as f64) * WEEK;
        let outer = self.r - (s + m) * self.thick;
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
    let sky = c.place.map(|p| Sky::build(p, sp.today_start - 2. * WEEK, sp.today_start + (turns + 2.) * WEEK));
    let today = day_of(c.now, c.zone);
    let (_, month, day) = civil(today);

    // Face point to the square's pixels, and back.
    let to_square = |fx: f32, fy: f32| (r + (fx - r) * tc - (fy - r) * ts, r + (fx - r) * ts + (fy - r) * tc);
    let to_face = |sx: f32, sy: f32| {
        let (dx, dy) = (sx - r, sy - r);
        (r + dx * tc + dy * ts, r + dy * tc - dx * ts)
    };

    let (white, black, grey) = (opaque([1.; 3]), opaque([0.; 3]), opaque([LINE_CODE; 3]));
    let dd = d as i64;

    // The hole, white: the day at 2^-1 of the hole's diameter, the month at half that above it, as the clock corner writes it (owner, 2026-11-10, and 2026-12-08: "Used the short name for Arabic for the month, not a decimal count"): its dozenal digit, months counted from Zil, in base twelve, else its three letters.
    let em = sp.hole;
    let mut b = [0u8; fmt::OUT];
    let day_s = fmt::number((day as i64) << 16, 0, 0, c.base, &mut b);
    let mut b2 = [0u8; 4];
    let month_s: &str = if c.base == 12 { char::from_u32(0x10 + month - 1).unwrap().encode_utf8(&mut b2) } else { MONTHS[month as usize - 1].1 };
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

    // The hole's black disc with its edge line, composited next, so it stands over any lettering reaching it (owner, 2026-12-08: "make sure the center circle gets drawn first so it's over the lettering").
    let (da, ma) = (1. / (1 << DAY_ALPHA_LOG2) as f32, 1. / (1 << MONTH_ALPHA_LOG2) as f32);
    let a16 = |v: f32| (v * 65535.) as u32;
    {
        // The hole is centred on the square whatever the turn: its pixels are the rows and columns within its radius of the centre.
        let (lo, hi) = ((r - sp.hole) as usize, (r + sp.hole) as usize + 1);
        for y in lo..hi {
            for x in lo..hi {
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                let rho = sqrtf(dx * dx + dy * dy);
                if rho < sp.hole {
                    let i = y * d + x;
                    let mut acc = px[i];
                    let cov = band(rho, sp.hole - 0.5 * hair, sp.hole + 0.5 * hair);
                    if cov > 0. {
                        acc = under(acc, cover(grey, a16(cov * da)));
                    }
                    px[i] = under(acc, black);
                }
            }
        }
    }

    // The day names round the outside, white on the ring's black: each centred on its wedge's angle (today's straddling the bottom, the days ahead counterclockwise, left to right along the bottom; the wedge is the same weekday on every turn), the three-letter names when the widest full one does not fit a wedge's arc with an em to spare.
    let size = names_size(d);
    let rho_names = r - r * (1. / (1 << MARGIN_LOG2) as f32) - 0.5 * size;
    let widest = DAYS.iter().fold(0f32, |w, n| { let v = glyphs.width(n.0, size); if v > w { v } else { w } });
    let full = widest <= rho_names * WEDGE - size;
    // 1970-01-01 was a Thursday: the weekday from Monday of day number z is (z + 3) mod 7.
    let weekday = (today + 3).rem_euclid(7) as usize;
    for k in 0..7usize {
        let n = DAYS[(weekday + k) % 7];
        let theta = sp.angle(sp.today_start + (k as f64 + 0.5) * DAY);
        arc(glyphs, if full { n.0 } else { n.1 }, size, rho_names, theta, r, (tc, ts), |x, y, a| {
            // WHY the bounds: a glyph's pixels come from its outline, and a letter near the circle's edge can reach a pixel past the square.
            if x >= 0 && y >= 0 && x < dd && y < dd {
                let i = y as usize * d + x as usize;
                px[i] = under(px[i], cover(white, a));
            }
        });
    }
    // The ring's black under the names, with the spiral's outermost line's outer half along the rim, composited before the dates (owner, 2026-12-08: "I'd do the same going out. under the days"), so a date on the week behind rolls out under it where its band leaves the rim, and nothing past the circle's edge, which the display trims.
    for y in 0..d {
        for x in 0..d {
            let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
            let rho = sqrtf(dx * dx + dy * dy);
            if rho > sp.r && rho <= r + 1. {
                let i = y * d + x;
                let mut acc = px[i];
                let cov = band(rho, sp.r - 0.5 * hair, sp.r + 0.5 * hair);
                if cov > 0. {
                    acc = under(acc, cover(grey, a16(cov * da)));
                }
                px[i] = under(acc, black);
            }
        }
    }

    // The sky's colour under a point of the face, linear light: black in the hole, past the rim and without a place.
    let ground = |fx: f32, fy: f32| -> [f32; 3] {
        let (dx, dy) = (fx - r, fy - r);
        let rho = sqrtf(dx * dx + dy * dy);
        let theta = {
            let a = atan2f(dx, -dy);
            if a < 0. { a + core::f32::consts::TAU } else { a }
        };
        match (&sky, sp.at(rho, theta)) {
            (Some(k), Some((t, _))) if rho <= sp.r => k.at(t),
            _ => [0.; 3],
        }
    };

    // The dates on the wedges of the month ahead and the week behind, each curved along the middle of its turn's band, the sky under each glyph flipped; the wedge a month begins in names the month after its date, as long a name as its arc holds.
    let size = sp.thick * 0.5;
    for k in -7..(7i64 << TURNS_LOG2) {
        let t_mid = sp.today_start + (k as f64 + 0.5) * DAY;
        // Centred on its band wherever that is: a day behind today, whose band the rim cuts, rolls out under the ring (owner: "keep the text rendering centered for all so it rolls out the edge rather than trying to fudge it and then make it disappear halfway").
        let (rho, theta) = (sp.radius(t_mid) - 0.5 * sp.thick, sp.angle(t_mid));
        let (_, m, dm) = civil(today + k);
        let mut b = [0u8; fmt::OUT];
        let date = fmt::number((dm as i64) << 16, 0, 0, c.base, &mut b);
        let mut text = Text::new();
        text.push(date);
        if dm == 1 {
            let room = rho * WEDGE - 0.5 * size;
            let names = MONTHS[m as usize - 1];
            for name in [names.0, names.1] {
                let mut t = Text::new();
                t.push(date).push(" ").push(name);
                if glyphs.width(t.as_str(), size) <= room {
                    text = t;
                    break;
                }
            }
        }
        arc(glyphs, text.as_str(), size, rho, theta, r, (tc, ts), |x, y, a| {
            // WHY the bounds: as the names', a turned glyph's outline can reach past the square.
            if x >= 0 && y >= 0 && x < dd && y < dd {
                let (gx, gy) = to_face(x as f32 + 0.5, y as f32 + 0.5);
                let s = ground(gx, gy);
                let i = y as usize * d + x as usize;
                px[i] = under(px[i], cover(opaque(core::array::from_fn(|ch| sqrtf(1. - s[ch]))), a));
            }
        });
    }

    // Every pixel: the now mark, the rays, the spiral's line, the sky.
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
            // The names' ring past the rim is opaque already (above): every pixel here is on the spiral.
            if rho > sp.r {
                continue;
            }
            let theta = {
                let a = atan2f(dx, -dy);
                if a < 0. { a + core::f32::consts::TAU } else { a }
            };
            // The hole is opaque already (above), so every pixel here is on the spiral.
            let Some((t, p)) = sp.at(rho, theta) else { continue };
            // The now mark, straight down from the rim thru the outermost band: a hair of white in a band of black three hairs wide, one layer.
            if rho >= sp.r - sp.thick {
                let s = rho * (theta - core::f32::consts::PI);
                let (cw, cb) = (band(s, -0.5 * hair, 0.5 * hair), band(s, -1.5 * hair, 1.5 * hair));
                if cb > 0. {
                    acc = under(acc, cover(white, a16(cw)) + cover(black, a16(cb - cw)));
                }
            }
            // The nearest ray: the day boundary it marks on this turn, a month's or a year's thicker and stronger.
            let v = (theta - sp.angle(sp.today_start)) / WEDGE;
            let delta = (v - libm::roundf(v)) * WEDGE;
            let t_ray = t + (delta / core::f32::consts::TAU) as f64 * WEEK;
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
    let half_px = 0.5 * WEEK / (core::f64::consts::TAU * rim(d) as f64);
    let midnight = midnight_before(c.now, c.zone) + DAY;
    let a = c.now + half_px;
    if a < midnight { a } else { midnight }
}
