//! The calendar puck's face (PUCKS.md "The calendar puck"; owner, 2026-12-06: "Calendar. ideas?", then "so today is at the bottom and the biggest wedge? And I presume we just do lines every day and line the weeks up so we get seven segments? Thicker lines for months or coloured?", and "That" to today outermost), drawn per pixel into the square as the tide's face is.
//!
//! - **A spiral, not a grid.** Time runs along an Archimedean spiral, one turn a week, winding inward with time (owner, 2026-12-08: "pretty sure the inside is the past and should be the future"), anchored on the moment in view: that moment is at the rim straight down from the centre, and the whole spiral turns with time, a turn a week, counterclockwise so the days read left to right along the bottom, so the mark stands still and vertical (owner, the same day: "Need the white now line to be perfectly vertical so the whole thing smoothly rotates"). The day in view is the outermost wedge, straddling the mark; the weeks ahead spiral inward a turn a week to the hole; the week behind lies along the rim outside the spiral's first turn, under the ring, thinning to nothing a turn back.
//!   The view is now until a finger moves it (`Chart::shift`, `Chart::turns`; owner, 2026-12-09): `TURNS_FIRST` weeks fill the circle from the rim to the hole at first.
//! - **Seven rays.** A day's boundary is a ray, and with a turn a week the same seven rays serve every turn, so the weekdays line up by construction. Hairlines, the C¹ edge, in the theme's ring colour at the tide's opacity; a ray stops at the hole.
//! - **Months thicker, not coloured.** The ray's segment where a month begins is twice as wide and twice as opaque (as the tide draws local midnight), a year's twice that again. Colour is kept for what means something.
//! - **Light on the days.** Each wedge is coloured by the sky at its moment, as the tide's sky is: the sun up lights the red and the green, the moon up the blue (yellow day, white day with the moon up, blue moonlit night, black night), so the daylight is a lighter sector of the wedge from sunrise to sunset, and the wedges brighten across the year. No place yet: black.
//! - **The spiral's line** between the turns, a hairline the same colour, and the hole's edge the innermost.
//! - **The mark** is the vertical line at the bottom, from the outermost band's inner edge to the rim, white with black edges as the tide's now bar; the face turns under it. With the view moved off now, now itself shows as the same mark in the theme's lit colour where its band falls on the face.
//! - **The hole** holds the day of the month in view large, in the person's base, and its month above it as the clock corner writes it: its dozenal digit (from Zil) in base twelve, its three letters otherwise, in the theme's text colour.
//! - **The names round the outside** (owner, 2026-12-08: "We should be able to curve each letter and wrap day names around the outside so we leave a smidgle of margin, then throw some dates and month names around"): a ring outside the spiral's rim, a margin of 2^-5 of the radius inside the circle's edge and the same inside it against the spiral, holds the seven day names, each curved round its wedge's angle letter by letter, every letter turned to the tangent where it stands (`arc`). Full names where the widest fits its wedge's arc with an em to spare, else the three-letter ones, the same cut for all seven.
//! - **The dates** on the wedges: each wedge of the weeks ahead and of the week behind carries its day of the month, curved along the middle of its turn's band, in the person's base; the wedge where a month begins carries the month's name after the date ("1 December", or "1 Dec" where the full name does not fit its arc, or the date alone on the tightest inner turn). Each glyph flips the sky under it (as the tide's times do), so a date reads on the day and on the night alike.
//! - **One orientation, as a bezel's**: every letter is on its arc, turned to the tangent with its top toward the centre, reading counterclockwise (owner, 2026-12-08: "Uniformity looks def better"; "flip both"), so the lettering is upright at the bottom (the day in view and the days beside it) and upside down at the top, a half week out, and the face turns under the mark with nothing ever flipping; the names' ring turns with the wedges it names. A flip at the horizontal would snap twice a week per name, and a continuous roll between the two orientations has to pass thru a radial stack of letters no ring this thin can hold.
//! - **The theme** (owner, 2026-12-09: "Smidge of colour and shading to follow the user/device theme for each too plz"): the ring's and the hole's grounds are the theme's plane colour, shaded a quarter darker toward the circle's edge and toward the hole's centre along a C∞ curve (`shade`); the lines its ring colour; the names and the hole's numbers its text colour; now off the view its lit colour. The sky and the dates on it keep their own colours, which mean something.
//! - **Words** are English for now (the display's clock corner writes its three-letter days and months in English in every language, 2026-11-10); the names move into ferros_lang's catalog when it has them.
//! - **Events** come later (the identity space); this face is the frame they go on.
//!
//! The gestures (owner, 2026-12-09: "a tap on the center circle does something, a drag from the center circle does something, a drag left-right-up-down outside moves the time in view"; "Dragging up from center zooms in, dragging down from center zooms out"; then, on the dates, "in/out-week, left/right-day"; `in_hole`, `hole_drag`, `date_drag`, read by the puck): a tap on the hole brings the view back to now with the span kept; a drag from the hole zooms with its vertical part (up in, down out: the weeks on the face halve or double per hole radius) and moves the view with its horizontal part, 2^MONTH_LOG2 days per hole width, both at once; a drag on the dates moves them as the paper under the finger: its radial part slides the days in and out a week per band without turning the face (outward later; `Chart::slide`; owner: "now the in/out spins very fast … Should move the days in and out and then snap to the week"), its turn about the centre turns the spiral a day per wedge (clockwise later). The view follows the finger smoothly and settles once it lifts (`snap_slide`, `snap_turns`, `settle`; owner: "it snaps to the week/bottom or whatever but during the drag ideally it's smooth", then "Week snap is good, day snap is unwanted"): the turn stays where the finger left it, the slide settles to whole weeks (then folded into the shift: a whole turn of the spiral is the same picture as a band of slide), the span to whole weeks, the remaining distance halving at each shown frame. The names' ring is the dates' for a drag; taps on the wedges are kept for picking a day once events exist.
//!
//! Compositing is front to back with `under` alone (ferros_puck::square, never Porter-Duff over): the hole's numbers, then its disc, then the day names and the ring's ground under them, then the dates, then the marks, the rays, the spiral's line, and the sky under all of it; a date that reaches the hole or the ring lands nothing there, so the week behind rolls out under the ring as its band leaves the rim.

use alloc::vec::Vec;
use ferros_glyphs::Glyphs;
use ferros_puck::draw::edge;
use ferros_puck::fmt;
use ferros_puck::square::{cover, under, Theme};
use ferros_puck::theme;
use ferros_puck::Stripes;
use ferros_sky::{Body, Place, DAY, EAGLE_EPOCH_UNIX_SECS, SUNRISE};
use libm::{atan2f, cosf, exp2f, floor, sinf, sqrtf, tanhf};

/// What the face is drawn from.
pub struct Chart {
    /// Now, Eagle seconds.
    pub now: f64,
    /// The view: the moment under the mark is now + `shift` (0: now), and `turns` weeks fill the face from the rim to the hole.
    pub shift: f64,
    pub turns: f32,
    /// The days slid in or out by a drag on the dates, seconds (owner, 2026-12-09: "Should move the days in and out and then snap to the week"): the spiral's bands moved radially by `slide` / WEEK of a band, its angles unmoved, so the days slide without the face turning; a whole week of slide is the same picture as a week of `shift`, which is what it settles into.
    pub slide: f64,
    /// The zone's offset the days are cut by (seconds east, ferros_sys::zone) and the person's base.
    pub zone: i64,
    pub base: u8,
    /// The place, for the sky on the wedges; none, black wedges.
    pub place: Option<Place>,
    /// The person's theme (ferros_puck::rt `theme`): text, text2, plane, ring, lit.
    pub theme: Theme,
}

pub const WEEK: f64 = 7. * DAY;
/// Weeks on the face before anyone zooms: 2^2, a month, with the week behind along the rim outside them.
pub const TURNS_FIRST: f32 = (1 << 2) as f32;
/// The hole in the middle, as a share of the radius: 2^-2.
const HOLE_LOG2: i32 = 2;
/// The hole's radius in Q14 of the circle's radius, the frame taps and drag points come in.
pub const HOLE_Q14: i64 = (1 << 14) >> HOLE_LOG2;
/// What a hole's width of horizontal drag from the hole moves the view: 2^5 days, about a month.
const MONTH_LOG2: i32 = 5;
/// The sky's samples: one per 2^10 s (17 minutes) at the finest, the altitude linear between them, so a sunrise lands within its minute on the outer turn; about 2^13 of them over a span wider than that asks (`Sky::build`).
const SAMPLE_LOG2: i32 = 10;
const SAMPLES_LOG2: i32 = 13;
/// A wedge: a seventh of a turn.
const WEDGE: f32 = core::f32::consts::TAU / 7.;
/// The margin round the names' ring, each side: 2^-5 of the radius.
const MARGIN_LOG2: i32 = 5;
/// The ground's shading: a quarter darker at the far edge.
const SHADE_LOG2: i32 = 2;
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
/// One orientation for the whole face, as a bezel's (owner, 2026-12-08: "Uniformity looks def better", then, on tops outward, "no no no, flip both. you had it right": tops inward, upright at the bottom where the day in view and the days beside it are, upside down at the top a half week out): the face turns a turn a week under the mark at the bottom, and a run that flipped at the horizontal would snap twice a week, while any continuous roll from one orientation to the other has to pass thru a radial stack of letters, which no ring this thin can hold (tried the same day).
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
/// The lines' opacities: a day's ray at 2^-2, a month's at 2^-1, a year's at 1; the spiral's line a day's.
const DAY_ALPHA_LOG2: i32 = 2;
const MONTH_ALPHA_LOG2: i32 = 1;

/// A line's width: 2^-9 of the diameter (the tide's hair).
fn hair(d: usize) -> f32 {
    d as f32 * (1. / (1 << 9) as f32)
}

/// floor for the pixel pass, branchless (owner, 2026-12-10: "anything else that could get rearranged or optimized"): the truncation toward zero, one instruction, less one where it rounded a negative up; libm's `floorf` is a software routine on aarch64 with branches, a few percent of a paint on its own.
/// Exact for |x| under 2^31, which every caller's is: a turn's share (|v| ≤ 1/2, `Spiral::at`), the turns from the anchor out to a pixel (under the weeks on the face plus the slide's, both far under 2^31), a ray's wedge from the day's first (under 2), an angle's turns (`wrap`, under 2).
#[inline]
fn floor_px(x: f32) -> f32 {
    let t = x as i32 as f32;
    t - (t > x) as i32 as f32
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
/// A theme colour's codes (G#RRGGBB, white at 255) as the face's (white at 1).
fn codes(rgb: u32) -> [f32; 3] {
    core::array::from_fn(|k| ((rgb >> (16 - 8 * k)) & 0xFF) as f32 * (1. / 255.))
}
/// A ground's shade: the plane's codes whole where w is 0, 2^-SHADE_LOG2 darker where w is 1; w is a squared distance, so the shade is C∞ at its centre and C¹ everywhere.
fn shade(plane: [f32; 3], w: f32) -> [f32; 3] {
    let k = 1. - w * (1. / (1 << SHADE_LOG2) as f32);
    [plane[0] * k, plane[1] * k, plane[2] * k].map(|c| dark(c) as f32)
}

/// A ground's shade along a radius, its darkness sampled every 2^-RAMP_LOG2 pixel from `lo` and linear between: three tanh a sample instead of three a pixel. The curve is a square of the radius, so linear between samples a sixteenth of a pixel apart is off by far less than one step of the 16-bit darkness (h²/8 of its second derivative: under a hundredth of a step on a 1024-pixel face).
struct Ramp {
    lo: f32,
    dark: Vec<[f32; 3]>,
}

const RAMP_LOG2: i32 = 4;

impl Ramp {
    /// The shade for radii in [lo, hi], its w at each radius given by `w`.
    fn new(plane: [f32; 3], lo: f32, hi: f32, w: impl Fn(f32) -> f32) -> Ramp {
        let n = ((hi - lo) * (1 << RAMP_LOG2) as f32) as usize + 2;
        Ramp { lo, dark: (0..n).map(|i| shade(plane, w(lo + i as f32 * (1. / (1 << RAMP_LOG2) as f32)))).collect() }
    }
    /// The opaque pixel at radius `rho`, which the caller holds in [lo, hi]: then the sample below it is at most n − 2 and the one above it in the table.
    fn at(&self, rho: f32) -> u64 {
        let u = (rho - self.lo) * (1 << RAMP_LOG2) as f32;
        let i = u as usize;
        let a = u - i as f32;
        let (p, q) = (self.dark[i], self.dark[i + 1]);
        let lane = |k: usize| (p[k] + (q[k] - p[k]) * a) as u64;
        0xFFFF << 48 | lane(0) << 32 | lane(1) << 16 | lane(2)
    }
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

/// The sky's samples over the face's weeks: the sun's and the moon's altitudes on a grid of `step` seconds from `first`.
struct Sky {
    place: Place,
    first: f64,
    step: f64,
    /// 1 / step: exact, the step being a power of two of seconds, so `at` multiplies where it divided.
    per: f64,
    /// The sun's and the moon's altitudes at each sample, side by side, so a lookup reads one place.
    alt: Vec<[f32; 2]>,
}

impl Sky {
    /// The grid a span asks for: the span cut into 2^SAMPLES_LOG2, never finer than 2^SAMPLE_LOG2 s, rounded up to a power of two of seconds so a zoom keeps one grid across a doubling of the span and the cache serves it. WHY the floor: both are resolutions, not bounds; finer than 17 minutes shows nothing more on the face, and without it a face zoomed out to a year would take a sample per 17 minutes of every day of it, which no frame has time for.
    fn step(from: f64, to: f64) -> f64 {
        let cut = (to - from) * (1. / (1u64 << SAMPLES_LOG2) as f64);
        let fine = (1u64 << SAMPLE_LOG2) as f64;
        let want = if cut > fine { cut } else { fine };
        libm::exp2(libm::ceil(libm::log2(want)))
    }
    fn build(place: Place, from: f64, to: f64, step: f64) -> Sky {
        let first = floor(from / step) * step;
        let n = ((to - first) / step) as usize + 2;
        let alt = (0..n)
            .map(|i| {
                let t = first + i as f64 * step;
                [ferros_sky::altitude(Body::Sun, t, place) as f32, ferros_sky::altitude(Body::Moon, t, place) as f32]
            })
            .collect();
        Sky { place, first, step, per: 1. / step, alt }
    }
    /// The sky at t (within the samples' span by construction: the face asks only for its own weeks): bit 0 the sun up, bit 1 the moon up, an index into the four skies (`skies`).
    fn at(&self, t: f64) -> usize {
        self.at_u(((t - self.first) * self.per) as f32)
    }
    /// `at` with the moment as samples on from the first, which the pixel pass makes from its turns (`Sky::grid`): the same sky without a 64-bit sum a pixel. In f32 the place among some 2^14 samples keeps 2^-10 of a sample, a second or so of the finest grid's 17 minutes.
    fn at_u(&self, u: f32) -> usize {
        let i = u as usize;
        let a = u - i as f32;
        let (p, q) = (self.alt[i], self.alt[i + 1]);
        let sun = p[0] + (q[0] - p[0]) * a;
        let moon = p[1] + (q[1] - p[1]) * a;
        (sun > SUNRISE as f32) as usize | ((moon > 0.) as usize) << 1
    }
    /// The samples at the moment `at` and per turn (a week) on from it: u = origin + turns · per_turn for `at_u`.
    fn grid(&self, at: f64) -> (f32, f32) {
        (((at - self.first) * self.per) as f32, (WEEK * self.per) as f32)
    }
    /// Whether these samples serve a face asking for [from, to] at `step`: the same place and grid, and the span inside them (`at` reads a sample and the next).
    fn covers(&self, place: Place, from: f64, to: f64, step: f64) -> bool {
        self.place == place && self.step == step && from >= self.first && to < self.first + (self.alt.len() - 1) as f64 * self.step
    }
}

/// The four skies as opaque pixels, by `Sky::at`'s index, and each flipped (a date's glyph over it): the sun lights the red and the green, the moon the blue, each channel's light the sum, as gamma-2 codes. Four colours, so the tanh of each is taken once a paint, not once a pixel.
fn skies() -> ([u64; 4], [u64; 4]) {
    let light = |k: usize| -> [f32; 3] { core::array::from_fn(|ch| (k & 1) as f32 * SKY_SUN[ch] + (k >> 1) as f32 * SKY_MOON[ch]) };
    (core::array::from_fn(|k| opaque(light(k).map(sqrtf))), core::array::from_fn(|k| opaque(light(k).map(|l| sqrtf(1. - l)))))
}

/// What the face keeps from one paint to the next: the sky's samples, rebuilt only when the place, the grid or a span outside them asks (a drag moves the view a little at a time, and the altitudes are a third of a paint).
pub struct Cache {
    sky: Option<Sky>,
    /// The grounds' shades, the hole's and the ring's, for a face this many pixels across in this plane colour: neither moves with the view, so they are made once a size and theme, not once a paint.
    grounds: Option<(usize, u32, Ramp, Ramp)>,
}

impl Cache {
    pub const fn new() -> Cache {
        Cache { sky: None, grounds: None }
    }
}

/// The spiral's geometry for a face of diameter d: the moment in view `at` (the spiral is anchored on it: the rim at the bottom, so the whole spiral turns with time and the mark stands still), that moment's local midnight (the rays' phase), its rim `r` (inside the names' ring), the hole's radius, a turn's radial thickness.
struct Spiral {
    at: f64,
    day_start: f64,
    r: f32,
    /// The radius the spiral's outer edge has at `at`: the rim, moved out by the slide.
    r0: f32,
    hole: f32,
    thick: f32,
    /// 1 / thick, for the pixel pass's lookup.
    per_thick: f32,
}

impl Spiral {
    fn new(at: f64, zone: i64, d: usize, turns: f32, slide: f64) -> Spiral {
        let r = rim(d);
        let hole = d as f32 * 0.5 * (1. / (1 << HOLE_LOG2) as f32);
        let thick = (r - hole) / turns;
        Spiral { at, day_start: midnight_before(at, zone), r, r0: r + (slide / WEEK) as f32 * thick, hole, thick, per_thick: 1. / thick }
    }
    /// The radius of the spiral's outer edge at time t: the rim at the moment in view (moved by the slide), a turn's thickness inward a week.
    fn radius(&self, t: f64) -> f32 {
        self.r0 - ((t - self.at) / WEEK) as f32 * self.thick
    }
    /// The angle of time t, clockwise from the top: the moment in view at the bottom, π, a turn a week (owner, 2026-12-08: "Need the white now line to be perfectly vertical so the whole thing smoothly rotates"), time running counterclockwise, so along the bottom the days read left to right as a line of numbers does (owner, 2026-12-09, on tomorrow to the left of today: "do people count 9 8 7 6 5 4 3 2 1 0 generally or is it 0 1 2 3 4 5").
    fn angle(&self, t: f64) -> f32 {
        core::f32::consts::PI - ((t - self.at) / WEEK) as f32 * core::f32::consts::TAU
    }
    /// The time whose turn passes just outside the point at radius `rho` and angle `theta` (clockwise from the top), and the point's place across that turn's band (0 at its inner edge, 1 at its outer): the wedge the point is in.
    /// Between the rim and the spiral's first turn the band is the week behind the moment in view, cut by the rim.
    /// None in the hole.
    fn at(&self, rho: f32, theta: f32) -> Option<(f64, f32)> {
        let (w, p) = self.turns_at(rho, theta)?;
        Some((self.at + w as f64 * WEEK, p))
    }
    /// `at` in turns on from the moment in view (weeks, f32) rather than Eagle seconds: the pixel pass's form, which finds the sky from it without a 64-bit sum.
    fn turns_at(&self, rho: f32, theta: f32) -> Option<(f32, f32)> {
        if rho < self.hole {
            return None;
        }
        // Turns on from the moment in view to this angle, counterclockwise, in [0, 1).
        let v = (core::f32::consts::PI - theta) / core::f32::consts::TAU;
        let s = v - floor_px(v);
        // The greatest whole turn m with the spiral at s + m turns outside rho: r0 − (s + m)·thick ≥ rho.
        let m = floor_px((self.r0 - rho) * self.per_thick - s);
        let outer = self.r0 - (s + m) * self.thick;
        Some((s + m, 1. - (outer - rho) * self.per_thick))
    }
}

/// An angle's difference the short way round, in [−π, π).
fn wrap(a: f32) -> f32 {
    a - core::f32::consts::TAU * floor_px((a + core::f32::consts::PI) * (1. / core::f32::consts::TAU))
}

/// Whether a tap or a drag point (Q14 of the radius, the face's frame) is in the hole.
pub fn in_hole(x: i16, y: i16) -> bool {
    (x as i64).pow(2) + (y as i64).pow(2) < HOLE_Q14 * HOLE_Q14
}

/// A drag step from the hole, (dx, dy) in Q14 of the radius with y down: the days it moves the view (the paper dragged right carries the past under the mark, so right is earlier, 2^MONTH_LOG2 days per hole width) and the factor on the weeks shown (down zooms out: double per hole radius; up halves).
pub fn hole_drag(dx: i16, dy: i16) -> (f64, f32) {
    let days = -(dx as f64) / (2 * HOLE_Q14) as f64 * (1 << MONTH_LOG2) as f64;
    (days, exp2f(dy as f32 / HOLE_Q14 as f32))
}

/// A turn's band, radially, in Q14 of the radius, at `turns` weeks on the face: the rim (the radius less the names' ring and its margins, the same share at every size) less the hole, over the turns.
fn band_q14(turns: f64) -> f64 {
    let d = 1usize << 10;
    (rim(d) as f64 / (d >> 1) as f64 * (1 << 14) as f64 - HOLE_Q14 as f64) / turns
}

/// A drag step on the dates, from one point to the next (Q14 of the radius, the face's frame), at `turns` weeks on the face, as the paper under the finger moves (owner, 2026-12-09: "in/out-week, left/right-day", then "now the in/out spins very fast … Should move the days in and out and then snap to the week"): the weeks its radial part slides the days, a band's thickness a week, outward later (a date dragged out to the rim comes under the mark), the face not turning (`Chart::slide`); and the days its turn about the centre moves the view, a wedge a day, clockwise later (the spiral runs counterclockwise with time, so the days to the right of the mark come under it).
pub fn date_drag(from: (i16, i16), to: (i16, i16), turns: f64) -> (f64, f64) {
    let rho = |(x, y): (i16, i16)| libm::sqrt((x as f64) * (x as f64) + (y as f64) * (y as f64));
    let weeks = (rho(to) - rho(from)) / band_q14(turns);
    let days = crate::timer::unwrap(crate::timer::angle(from.0, from.1), crate::timer::angle(to.0, to.1)) * 7.;
    (weeks, days)
}

/// Where a drag's in and out settles (owner, 2026-12-09: "Should move the days in and out and then snap to the week"): the nearest whole week of slide, the same picture as that many weeks of shift, into which the caller folds it once landed.
pub fn snap_slide(weeks: f64) -> f64 {
    libm::round(weeks) * WEEK
}

/// The span a zoom settles to: whole weeks, so the hole sits on a spiral line; a span under a week has no geometry (a turn thicker than the rim to the hole), so the nearest whole is at least one.
pub fn snap_turns(turns: f64) -> f64 {
    let t = libm::round(turns);
    if t < 1. { 1. } else { t }
}

/// A view as the settle moves it: the shift (seconds, the turn of the spiral), the slide (seconds, its days moved in or out), the weeks on the face.
pub type Pose = (f64, f64, f64);

/// One step of the settle toward `target` for `frames` shown frames (the frame timer on shown frames every post-lift motion runs on: the remaining distance halves a frame, a missed frame counted), on a face `d` pixels across: the pose after it, and whether it has landed (every remaining distance under half a pixel: the shift's along the rim, the slide's across a band, the span's at the innermost turn), on which the caller takes the target exactly.
pub fn settle((shift, slide, turns): Pose, (ts, tl, tt): Pose, frames: u32, d: usize) -> (Pose, bool) {
    let k = exp2f(-(frames as f32)) as f64;
    let (shift, slide, turns) = (ts + (shift - ts) * k, tl + (slide - tl) * k, tt + (turns - tt) * k);
    let rim = rim(d) as f64;
    let hole = d as f64 * 0.5 * (1. / (1 << HOLE_LOG2) as f64);
    let along = libm::fabs(shift - ts) / WEEK * core::f64::consts::TAU * rim;
    let across = libm::fabs(slide - tl) / WEEK * (rim - hole) / turns;
    let inward = (rim - hole) * libm::fabs(turns - tt) / turns;
    ((shift, slide, turns), along < 0.5 && across < 0.5 && inward < 0.5)
}

/// Draw the face into `px` (`d` a side, cleared) at the view's turn, its pixel pass in the stripes `stripes` makes (ferros_puck `Stripes`: the device's workers, or the caller's thread alone).
pub fn paint(px: &mut [u64], d: usize, (tc, ts): (f32, f32), c: &Chart, cache: &mut Cache, glyphs: &mut Glyphs, stripes: Stripes) {
    let r = d as f32 * 0.5;
    let hair = hair(d);
    let sp = Spiral::new(c.now + c.shift, c.zone, d, c.turns, c.slide);
    // The moments the pixels ask for: a point's turn is within one turn past the rim's own (rho ≤ r + 1, so s + m < 1 + 1 / thick) and no further back than the hole's (s + m ≥ −turns), both moved by the slide; the samples reach a week past either.
    let (from, to) = (sp.day_start + c.slide - 2. * WEEK, sp.day_start + c.slide + (c.turns as f64 + 2.) * WEEK);
    let sky = c.place.map(|p| {
        let step = Sky::step(from, to);
        if !cache.sky.as_ref().is_some_and(|k| k.covers(p, from, to, step)) {
            // Built half the span wider each side, so a drag stays inside it for a while.
            let half = 0.5 * (to - from);
            cache.sky = Some(Sky::build(p, from - half, to + half, step));
        }
        cache.sky.as_ref().unwrap()
    });
    let (sky_px, flip_px) = skies();
    let viewed = day_of(sp.at, c.zone);
    // The hole names the day a lift would settle on: the slide's nearest whole week on from the moment in view (`snap_slide`), so a drag in or out shows where it will land.
    let (_, month, day) = civil(viewed + 7 * libm::round(c.slide / WEEK) as i64);
    let plane = codes(c.theme[theme::PLANE as usize]);
    let (text, line, lit) = (opaque(codes(c.theme[theme::TEXT as usize])), opaque(codes(c.theme[theme::RING as usize])), opaque(codes(c.theme[theme::LIT as usize])));

    // Face point to the square's pixels, and back.
    let to_square = |fx: f32, fy: f32| (r + (fx - r) * tc - (fy - r) * ts, r + (fx - r) * ts + (fy - r) * tc);
    let to_face = |sx: f32, sy: f32| {
        let (dx, dy) = (sx - r, sy - r);
        (r + dx * tc + dy * ts, r + dy * tc - dx * ts)
    };

    let (white, black) = (opaque([1.; 3]), opaque([0.; 3]));
    let dd = d as i64;

    // The hole's numbers, the theme's text colour: the day at 2^-1 of the hole's diameter, the month at half that above it, as the clock corner writes it (owner, 2026-11-10, and 2026-12-08: "Used the short name for Arabic for the month, not a decimal count"): its dozenal digit, months counted from Zil, in base twelve, else its three letters.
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
                px[i] = under(px[i], cover(text, a));
            }
        });
    }

    let (da, ma) = (1. / (1 << DAY_ALPHA_LOG2) as f32, 1. / (1 << MONTH_ALPHA_LOG2) as f32);
    let a16 = |v: f32| (v * 65535.) as u32;
    let plane_rgb = c.theme[theme::PLANE as usize];
    if !cache.grounds.as_ref().is_some_and(|g| g.0 == d && g.1 == plane_rgb) {
        let hole2 = sp.hole * sp.hole;
        let ring_w = r - sp.r;
        // The hole darker toward its centre: w is 1 at it and 0 at the edge. The ring darker toward the circle's edge: w is 0 at the rim and 1 at the edge, for radii in (rim, r + 1].
        let hole = Ramp::new(plane, 0., sp.hole, |rho| 1. - rho * rho / hole2);
        let ring = Ramp::new(plane, sp.r, r + 1., |rho| ((rho - sp.r) / ring_w) * ((rho - sp.r) / ring_w));
        cache.grounds = Some((d, plane_rgb, hole, ring));
    }
    // Made just above when missing.
    let (hole_ramp, ring_ramp) = cache.grounds.as_ref().map(|g| (&g.2, &g.3)).unwrap();
    let hole2 = sp.hole * sp.hole;
    // Whether a square pixel lies on one of the two grounds, which are opaque: the hole's disc and the names' ring out to the circle's edge and a pixel past. The lettering that comes after them in the layering (the dates) lands nothing there.
    let on_ground = |x: i64, y: i64| {
        let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
        let rho2 = dx * dx + dy * dy;
        if rho2 < hole2 {
            return true;
        }
        let rho = sqrtf(rho2);
        rho > sp.r && rho <= r + 1.
    };

    // The day names round the outside, the theme's text colour on the ring: each centred on its wedge's angle (the day in view straddling the bottom, the days ahead counterclockwise, left to right along the bottom; the wedge is the same weekday on every turn), the three-letter names when the widest full one does not fit a wedge's arc with an em to spare.
    let size = names_size(d);
    let rho_names = r - r * (1. / (1 << MARGIN_LOG2) as f32) - 0.5 * size;
    let widest = DAYS.iter().fold(0f32, |w, n| { let v = glyphs.width(n.0, size); if v > w { v } else { w } });
    let full = widest <= rho_names * WEDGE - size;
    // 1970-01-01 was a Thursday: the weekday from Monday of day number z is (z + 3) mod 7.
    let weekday = (viewed + 3).rem_euclid(7) as usize;
    for k in 0..7usize {
        let n = DAYS[(weekday + k) % 7];
        let theta = sp.angle(sp.day_start + (k as f64 + 0.5) * DAY);
        arc(glyphs, if full { n.0 } else { n.1 }, size, rho_names, theta, r, (tc, ts), |x, y, a| {
            // WHY the bounds: a glyph's pixels come from its outline, and a letter near the circle's edge can reach a pixel past the square.
            if x >= 0 && y >= 0 && x < dd && y < dd {
                let i = y as usize * d + x as usize;
                px[i] = under(px[i], cover(text, a));
            }
        });
    }
    // The sky's colour under a point of the face, linear light: black in the hole, past the rim and without a place.
    let ground = |fx: f32, fy: f32| -> usize {
        let (dx, dy) = (fx - r, fy - r);
        let rho = sqrtf(dx * dx + dy * dy);
        let theta = {
            let a = atan2f(dx, -dy);
            if a < 0. { a + core::f32::consts::TAU } else { a }
        };
        match (sky, sp.at(rho, theta)) {
            (Some(k), Some((t, _))) if rho <= sp.r => k.at(t),
            _ => 0,
        }
    };

    // The dates on the wedges of the weeks ahead and the week behind, each curved along the middle of its turn's band, the sky under each glyph flipped; the wedge a month begins in names the month after its date, as long a name as its arc holds.
    let size = sp.thick * 0.5;
    // The days on the face: the week behind the rim to the hole's turn, moved by the slide's days.
    let o = floor(c.slide / DAY) as i64;
    for k in (o - 7)..(o + (7. * c.turns) as i64 + 7) {
        let t_mid = sp.day_start + (k as f64 + 0.5) * DAY;
        // Centred on its band wherever that is: a day behind, whose band the rim cuts, rolls out under the ring (owner: "keep the text rendering centered for all so it rolls out the edge rather than trying to fudge it and then make it disappear halfway"); a day past the hole lands nothing.
        let (rho, theta) = (sp.radius(t_mid) - 0.5 * sp.thick, sp.angle(t_mid));
        let (_, m, dm) = civil(viewed + k);
        let mut b = [0u8; fmt::OUT];
        let date = fmt::number((dm as i64) << 16, 0, 0, c.base, &mut b);
        let mut label = Text::new();
        label.push(date);
        if dm == 1 {
            let room = rho * WEDGE - 0.5 * size;
            let names = MONTHS[m as usize - 1];
            for name in [names.0, names.1] {
                let mut t = Text::new();
                t.push(date).push(" ").push(name);
                if glyphs.width(t.as_str(), size) <= room {
                    label = t;
                    break;
                }
            }
        }
        arc(glyphs, label.as_str(), size, rho, theta, r, (tc, ts), |x, y, a| {
            // WHY the bounds: as the names', a turned glyph's outline can reach past the square.
            if x >= 0 && y >= 0 && x < dd && y < dd && !on_ground(x, y) {
                let (gx, gy) = to_face(x as f32 + 0.5, y as f32 + 0.5);
                let s = ground(gx, gy);
                let i = y as usize * d + x as usize;
                px[i] = under(px[i], cover(flip_px[s], a));
            }
        });
    }

    // Now itself, when the view has moved off it: its angle and the outer edge of its band, for the lit mark where that band falls on the face.
    let now_mark = (c.shift != 0. || c.slide != 0.).then(|| (sp.angle(c.now), sp.radius(c.now)));
    // The angle of the ray at the day in view's first moment, from which the nearest ray is a whole number of wedges.
    let ray0 = sp.angle(sp.day_start);
    // The sky's samples from the moment in view and per turn (`Sky::grid`).
    let grid = sky.map_or((0., 0.), |k| k.grid(sp.at));

    // Every pixel, in stripes of rows across the cores (`stripes`), front to back under what the lettering left: on the hole, its disc's edge line and its ground; on the names' ring, the rim's line and its ground (owner, 2026-12-08: "I'd do the same going out. under the days"); on the spiral, the marks, the rays, the spiral's line, the sky. Past the circle's edge and a pixel, nothing: the display trims it.
    // The two grounds were passes of their own before 2026-12-10, each over its own pixels before the dates; the dates now skip the grounds' pixels (`on_ground`), so one pass after them lays the same layers in the same order, its pixel's radius taken once.
    let base = px.as_mut_ptr() as usize;
    let edge2 = (r + 1.) * (r + 1.);
    let pass = |y0: usize, y1: usize| {
        // SAFETY: rows y0 to y1 of the d × d square, which `stripes` hands to one call only; no other stripe touches them, and `px` outlives `stripes`, which returns once every stripe has run.
        let rows = unsafe { core::slice::from_raw_parts_mut((base as *mut u64).add(y0 * d), (y1 - y0) * d) };
        for y in y0..y1 {
            for x in 0..d {
                let i = (y - y0) * d + x;
                if rows[i] >> 48 == 0xFFFF {
                    continue;
                }
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                let rho2 = dx * dx + dy * dy;
                if rho2 > edge2 {
                    continue;
                }
                let rho = sqrtf(rho2);
                let mut acc = rows[i];
                // The hole's disc with its edge line, over any lettering reaching it (owner, 2026-12-08: "make sure the center circle gets drawn first so it's over the lettering").
                if rho2 < hole2 {
                    let cov = band(rho, sp.hole - 0.5 * hair, sp.hole + 0.5 * hair);
                    if cov > 0. {
                        acc = under(acc, cover(line, a16(cov * da)));
                    }
                    rows[i] = under(acc, hole_ramp.at(rho));
                    continue;
                }
                // The names' ring, with the outer half of the spiral's outermost line along the rim.
                if rho > sp.r {
                    let cov = band(rho, sp.r - 0.5 * hair, sp.r + 0.5 * hair);
                    if cov > 0. {
                        acc = under(acc, cover(line, a16(cov * da)));
                    }
                    rows[i] = under(acc, ring_ramp.at(rho));
                    continue;
                }
                // The spiral, in the face's own frame: the radius is the square's, the angle turned back by the view.
                let (fx, fy) = (dx * tc + dy * ts, dy * tc - dx * ts);
                let theta = {
                    let a = atan2f(fx, -fy);
                    if a < 0. { a + core::f32::consts::TAU } else { a }
                };
                let Some((w, p)) = sp.turns_at(rho, theta) else { continue };
                // The mark, straight down from the rim thru the outermost band: a hair of white in a band of black three hairs wide, one layer.
                if rho >= sp.r - sp.thick {
                    let s = rho * (theta - core::f32::consts::PI);
                    let (cw, cb) = (band(s, -0.5 * hair, 0.5 * hair), band(s, -1.5 * hair, 1.5 * hair));
                    if cb > 0. {
                        acc = under(acc, cover(white, a16(cw)) + cover(black, a16(cb - cw)));
                    }
                }
                // Now, off the view: the same mark in the lit colour, thru now's own band.
                if let Some((na, nr)) = now_mark {
                    if rho <= nr && rho >= nr - sp.thick {
                        let s = rho * wrap(theta - na);
                        let (cw, cb) = (band(s, -0.5 * hair, 0.5 * hair), band(s, -1.5 * hair, 1.5 * hair));
                        if cb > 0. {
                            acc = under(acc, cover(lit, a16(cw)) + cover(black, a16(cb - cw)));
                        }
                    }
                }
                // The nearest ray: the day boundary it marks on this turn, a month's or a year's thicker and stronger.
                let v = (theta - ray0) * (1. / WEDGE);
                let delta = (v - floor_px(v + 0.5)) * WEDGE;
                // Only near a ray is its date looked up: the widest, a year's, reaches two hairs and the edge's half pixel from its centre, and past that every ray's coverage is exactly 0.
                if libm::fabsf(rho * delta) < 2. * hair + 0.5 {
                    let t_ray = sp.at + (w + delta * (1. / core::f32::consts::TAU)) as f64 * WEEK;
                    let (_, m_ray, d_ray) = civil(day_of(t_ray + 0.5 * DAY, c.zone));
                    let (w, alpha) = if d_ray == 1 { if m_ray == 1 { (4., 1.) } else { (2., ma) } } else { (1., da) };
                    let cov = band(rho * delta, -0.5 * w * hair, 0.5 * w * hair) * alpha;
                    if cov > 0. {
                        acc = under(acc, cover(line, a16(cov)));
                    }
                }
                // The spiral's line: this band's inner and outer edges.
                let (inner, outer) = ((1. - p) * sp.thick, p * sp.thick);
                let cov = (band(inner, -0.5 * hair, 0.5 * hair) + band(outer, -0.5 * hair, 0.5 * hair)) * da;
                if cov > 0. {
                    acc = under(acc, cover(line, a16(cov)));
                }
                // The sky at this moment, opaque.
                let s = match sky {
                    Some(k) => k.at_u(grid.0 + w * grid.1),
                    None => 0,
                };
                rows[i] = under(acc, sky_px[s]);
            }
        }
    };
    stripes(d, &pass);
}

/// When the face next changes (Eagle seconds): the face moving half a pixel along the rim under the mark, or the day in view turning over, whichever is first.
pub fn deadline(c: &Chart, d: usize) -> f64 {
    let half_px = 0.5 * WEEK / (core::f64::consts::TAU * rim(d) as f64);
    let at = c.now + c.shift;
    let midnight = c.now + (midnight_before(at, c.zone) + DAY - at);
    let a = c.now + half_px;
    if a < midnight { a } else { midnight }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lift_snaps_the_slide_to_weeks_and_the_span_to_whole_weeks() {
        assert_eq!(snap_slide(0.3), 0.);
        assert_eq!(snap_slide(-0.7), -WEEK);
        assert_eq!(snap_turns(3.4), 3.);
        assert_eq!(snap_turns(0.2), 1.);
    }

    #[test]
    fn a_whole_week_of_slide_is_a_week_of_shift() {
        let (a, b) = (Spiral::new(1.8e9, -28800, 650, 4., 2. * WEEK), Spiral::new(1.8e9 + 2. * WEEK, -28800, 650, 4., 0.));
        for (rho, theta) in [(200f32, 0.3f32), (150., 2.9), (260., 5.5), (100., 1.)] {
            let (ta, pa) = a.at(rho, theta).unwrap();
            let (tb, pb) = b.at(rho, theta).unwrap();
            assert!((ta - tb).abs() < 1. && (pa - pb).abs() < 1e-3, "{rho} {theta}: {ta} {pa} against {tb} {pb}");
        }
    }

    #[test]
    fn a_date_drag_reads_radius_as_weeks_and_turn_as_days() {
        let band = band_q14(4.);
        // Straight down from the hole's edge outward by one band: a week later, no days.
        let from = (0i16, (HOLE_Q14 + 1000) as i16);
        let to = (0i16, (HOLE_Q14 as f64 + 1000. + band) as i16);
        let (w, d) = date_drag(from, to, 4.);
        assert!((w - 1.).abs() < 1e-3 && d.abs() < 1e-9, "{w} {d}");
        // A seventh of a turn clockwise at the same radius: a day later, no weeks.
        let r = 10000f64;
        let a = core::f64::consts::TAU / 7.;
        let p = |t: f64| ((r * libm::sin(t)) as i16, (-r * libm::cos(t)) as i16);
        let (w, d) = date_drag(p(core::f64::consts::PI), p(core::f64::consts::PI + a), 4.);
        assert!(w.abs() < 1e-3 && (d - 1.).abs() < 1e-3, "{w} {d}");
    }

    #[test]
    fn the_settle_halves_each_frame_and_lands_within_a_few() {
        let target = (WEEK, 0., 4.);
        let mut v = (1.9 * WEEK, 0., 6.);
        let mut frames = 0;
        loop {
            let (next, landed) = settle(v, target, 1, 650);
            assert!((next.0 - target.0).abs() <= (v.0 - target.0).abs() * 0.5 + 1e-6);
            v = next;
            frames += 1;
            if landed {
                break;
            }
            assert!(frames < 16, "no landing in {frames} frames: {v:?}");
        }
        // Two missed frames step as two: the remaining distance quarters.
        let (two, _) = settle((1.9 * WEEK, 0., 6.), target, 2, 650);
        assert!(((two.0 - target.0) - 0.9 * WEEK * 0.25).abs() < 1.);
    }
}
