//! The calendar puck's face (PUCKS.md "The calendar puck"; owner, 2026-12-06: "Calendar. ideas?", then "so today is at the bottom and the biggest wedge? And I presume we just do lines every day and line the weeks up so we get seven segments? Thicker lines for months or coloured?", and "That" to today outermost), drawn per pixel into the square as the tide's face is.
//!
//! - **A spiral, not a grid.** Time runs along an Archimedean spiral, one turn a week, winding inward with time (owner, 2026-12-08: "pretty sure the inside is the past and should be the future"), anchored on the moment in view: that moment is at the rim straight down from the centre, and the whole spiral turns with time, a turn a week, counterclockwise so the days read left to right along the bottom, so the mark stands still and vertical (owner, the same day: "Need the white now line to be perfectly vertical so the whole thing smoothly rotates"). The day in view is the outermost wedge, straddling the mark; the weeks ahead spiral inward a turn a week to the hole; the week behind lies along the rim outside the spiral's first turn, under the ring, thinning to nothing a turn back.
//!   The view is now until a finger moves it (`Chart::shift`, `Chart::turns`; owner, 2026-12-09): `TURNS_FIRST` weeks fill the circle from the rim to the hole at first.
//! - **Seven rays.** A day's boundary is a ray, and with a turn a week the same seven rays serve every turn, so the weekdays line up by construction. Each a line a pixel to each side of its place (owner, 2026-12-10: "this is strictly the aligned spiral that's 1px"), in the theme's ring colour at the tide's opacity; a ray stops at the hole.
//! - **Months thicker, not coloured.** The ray's segment where a month begins is two hairs wide (a hair 2^-9 of the diameter) and twice as opaque (as the tide draws local midnight), a year's four hairs and whole. Colour is kept for what means something.
//! - **Black days.** The wedges are black and the dates on them white (owner, 2026-12-10, on the sun and the moon the face had borrowed from the tide puck: "I also never said it. I said calendar. Don't we have a tide puck?"). Until then each wedge was the sky at its moment where the person was, yellow with the sun up and blue with the moon, which needed their place; the face asks for none now.
//! - **The spiral's line** between the turns, the same line as a ray, and the hole's edge and the rim the same again.
//! - **The mark** is the vertical line at the bottom, from the outermost band's inner edge to the rim, white with black edges as the tide's now bar; the face turns under it. With the view moved off now, now itself shows as the same mark in the theme's lit colour where its band falls on the face.
//! - **The hole** holds the day of the month in view large, in the person's base, and its month above it as the clock corner writes it: its dozenal digit (from Zil) in base twelve, its three letters otherwise, in the theme's text colour, and its year under it in the person's base (owner, 2026-12-11: "We need the year in the calendar"), as large as the month where its run fits the hole there and smaller where it does not (a dozenal digit is an em wide).
//! - **The names round the outside** (owner, 2026-12-08: "We should be able to curve each letter and wrap day names around the outside so we leave a smidgle of margin, then throw some dates and month names around"): a ring outside the spiral's rim, a margin of 2^-5 of the radius inside the circle's edge and the same inside it against the spiral, holds the seven day names, each curved round its wedge's angle letter by letter, every letter turned to the tangent where it stands (`arc`). Full names where the widest fits its wedge's arc with an em to spare, else the three-letter ones, the same cut for all seven.
//! - **The dates** on the wedges: each wedge of the weeks ahead and of the week behind carries its day of the month, curved along the middle of its turn's band, in the person's base; the wedge where a month begins carries the month's name after the date ("1 December", or "1 Dec" where the full name does not fit its arc, or the date alone on the tightest inner turn). White on the black wedges.
//! - **One orientation, as a bezel's**: every letter is on its arc, turned to the tangent with its top toward the centre, reading counterclockwise (owner, 2026-12-08: "Uniformity looks def better"; "flip both"), so the lettering is upright at the bottom (the day in view and the days beside it) and upside down at the top, a half week out, and the face turns under the mark with nothing ever flipping; the names' ring turns with the wedges it names. A flip at the horizontal would snap twice a week per name, and a continuous roll between the two orientations has to pass thru a radial stack of letters no ring this thin can hold.
//! - **The theme** (owner, 2026-12-09: "Smidge of colour and shading to follow the user/device theme for each too plz"): the ring's and the hole's grounds are the theme's plane colour, shaded a quarter darker toward the circle's edge and toward the hole's centre along a C∞ curve (`shade`); the lines its ring colour; the names and the hole's numbers its text colour; now off the view its lit colour. The wedges stay black and the dates white.
//! - **Words** are English for now (the display's clock corner writes its three-letter days and months in English in every language, 2026-11-10); the names move into ferros_lang's catalog when it has them.
//! - **Events** come later (the identity space); this face is the frame they go on.
//!
//! The gestures (owner, 2026-12-09: "a tap on the center circle does something, a drag from the center circle does something, a drag left-right-up-down outside moves the time in view"; "Dragging up from center zooms in, dragging down from center zooms out"; then, on the dates, "in/out-week, left/right-day"; `in_hole`, `hole_drag`, `date_drag`, read by the puck): a tap on the hole brings the view back to now with the span kept; a drag from the hole zooms with its vertical part (up in, down out: the weeks on the face halve or double per hole radius) and slides the days in or out with its horizontal part, the weeks on the face per hole width, the face not turning (owner, 2026-12-10: "swipe left/right amount of time movement should be smooth and be scaled based on the number of spirals"), both at once; a drag on the dates moves them as the paper under the finger: its radial part slides the days in and out a week per band without turning the face (outward later; `Chart::slide`; owner: "now the in/out spins very fast … Should move the days in and out and then snap to the week"), its turn about the centre turns the spiral a day per wedge (clockwise later). The view follows the finger smoothly and settles once it lifts (`snap_slide`, `snap_turns`, `settle`; owner: "it snaps to the week/bottom or whatever but during the drag ideally it's smooth", then "Week snap is good, day snap is unwanted"): the turn stays where the finger left it, the slide settles to whole weeks (then folded into the shift: a whole turn of the spiral is the same picture as a band of slide), the span to whole weeks, the remaining distance halving at each shown frame. The names' ring is the dates' for a drag; taps on the wedges are kept for picking a day once events exist.
//!
//! Two layers (owner, 2026-12-10, on a drag's frames at 23 to 28 ms with eight cores painting every pixel: "Or we compute the spiral entirely on the GPU every frame and the CPU literally does lettering and lines"). The **ink** (`ink`) is what this crate draws into the square: the lettering, the marks, a month's and a year's thicker rays. The **fill** (`fill`, ferros_puck::fill `WeekSpiral`) is everything under it, as numbers: the seven rays, the spiral's line, the two circles and the grounds, which the display's GPU works out at every pixel of every frame it shows, so a view that moves costs this side the ink alone (1.3 to 1.6 ms for a 1344-pixel face on the host, where the whole face was 37). `paint` is both on the CPU, for a display that takes no fill and for the host's pictures.
//!
//! Compositing is front to back with `under` alone (ferros_puck::square, never Porter-Duff over): the hole's numbers, the day names, the dates, the marks and the thicker rays are the ink, in that order; under it the fill, itself the lines under nothing and the hole's disc, the ring's ground or the black of the wedges under them. A date that reaches the hole or the ring lands nothing there (the grounds are in front of everything on the spiral), so the week behind rolls out under the ring as its band leaves the rim.

use ferros_glyphs::Glyphs;
use ferros_puck::draw::edge;
use ferros_puck::fill::WeekSpiral;
use ferros_puck::fmt;
use ferros_puck::square::{cover, share, under, Theme};
use ferros_puck::theme;
use ferros_puck::Stripes;
use ferros_sky::{DAY, EAGLE_EPOCH_UNIX_SECS};
use libm::{cosf, exp2f, floor, sinf, sqrtf, tanhf};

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
/// What a hole's width of horizontal drag from the hole slides the days, in spans (the weeks on the face): 2^0, the whole face once.
const SWIPE_SPANS_LOG2: i32 = 0;
/// A wedge: a seventh of a turn.
const WEDGE: f32 = core::f32::consts::TAU / 7.;
/// Where the hole's three lines stand from its middle, in hole radii: the day 2^-3 below, the month 2^-1 + 2^-3 above (the two as far apart as they were before the year came, moved up 2^-3 together), the year 2^-1 + 2^-2 below.
const DAY_OFF: f32 = 0.125;
const MONTH_OFF: f32 = 0.5 + 0.125;
const YEAR_OFF: f32 = 0.5 + 0.25;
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

/// The lines' opacities: a day's ray at 2^-1 (owner, 2026-12-10, on the fill's lines at 2^-2 on the Pro: "1 stop brighter on the line", "spiral line and week lines"), a month's at 2^-1 and twice as wide, a year's at 1; the spiral's line and the two circles a day's.
const DAY_ALPHA_LOG2: i32 = 1;
const MONTH_ALPHA_LOG2: i32 = 1;
/// The half width of the lines the fill draws (the seven rays, the spiral's line, the hole's edge and the rim), glass pixels: 2^0, a peak whole on the line and nothing a pixel from it (owner, 2026-12-10: "this is strictly the aligned spiral that's 1px").
const LINE_HALF_LOG2: i32 = 0;

/// The width of a line in the ink (a month's and a year's rays, the marks): 2^-9 of the diameter (the tide's hair).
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
/// A theme colour's codes (G#RRGGBB, white at 255) as the face's (white at 1).
fn codes(rgb: u32) -> [f32; 3] {
    core::array::from_fn(|k| ((rgb >> (16 - 8 * k)) & 0xFF) as f32 * (1. / 255.))
}
/// A ground's light at w (16-bit, a channel): the plane's codes whole where w is 0 and 2^-SHADE_LOG2 darker where w is 1, as an opaque pixel's light (its g2t code).
fn shade(plane: [f32; 3], w: f32) -> [f32; 3] {
    let k = 1. - w * (1. / (1 << SHADE_LOG2) as f32);
    [plane[0] * k, plane[1] * k, plane[2] * k].map(|c| 65535. - dark(c) as f32)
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
    /// None in the hole. The tests' form of what the fill draws (`fill`): a line where the turns are whole.
    #[cfg(test)]
    fn at(&self, rho: f32, theta: f32) -> Option<(f64, f32)> {
        if rho < self.hole {
            return None;
        }
        // Turns on from the moment in view to this angle, counterclockwise, in [0, 1).
        let v = (core::f32::consts::PI - theta) / core::f32::consts::TAU;
        let s = v - libm::floorf(v);
        // The greatest whole turn m with the spiral at s + m turns outside rho: r0 − (s + m)·thick ≥ rho.
        let m = libm::floorf((self.r0 - rho) * self.per_thick - s);
        let outer = self.r0 - (s + m) * self.thick;
        Some((self.at + (s + m) as f64 * WEEK, 1. - (outer - rho) * self.per_thick))
    }
}

/// Whether a tap or a drag point (Q14 of the radius, the face's frame) is in the hole.
pub fn in_hole(x: i16, y: i16) -> bool {
    (x as i64).pow(2) + (y as i64).pow(2) < HOLE_Q14 * HOLE_Q14
}

/// A drag step from the hole, (dx, dy) in Q14 of the radius with y down, at `turns` weeks on the face: the weeks it slides the days in or out (`Chart::slide`; the paper dragged right carries the past under the mark, so right is earlier) and the factor on the weeks shown (down zooms out: double per hole radius; up halves).
/// The slide is the weeks on the face per hole width (owner, 2026-12-10: "swipe left/right amount of time movement should be smooth and be scaled based on the number of spirals"): a pixel of the finger moves the bands the same distance at every span, a little over a pixel (the rim less the hole, over the hole's width), where the 2^5 days a hole width it moved before, as shift, turned the Pro's 1344-pixel face 5° a pixel of the finger at every span.
pub fn hole_drag(dx: i16, dy: i16, turns: f64) -> (f64, f32) {
    let weeks = -(dx as f64) / (2 * HOLE_Q14) as f64 * turns * (1 << SWIPE_SPANS_LOG2) as f64;
    (weeks, exp2f(dy as f32 / HOLE_Q14 as f32))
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

/// The fill under the face's ink (ferros_puck::fill; owner, 2026-12-10: "we compute the spiral entirely on the GPU every frame and the CPU literally does lettering and lines"): the seven day rays, the spiral's line, the hole's edge and the rim, each a peak a pixel to each side of its line, on black between the hole and the rim and on the two shaded grounds, for a face `d` pixels across at the view's turn.
/// The display works it out at every pixel of every frame it shows; `paint` does the same on the CPU.
pub fn fill(c: &Chart, d: usize, (tc, ts): (f32, f32)) -> WeekSpiral {
    let sp = Spiral::new(c.now + c.shift, c.zone, d, c.turns, c.slide);
    // The view's turn, in turns.
    let view = libm::atan2(ts as f64, tc as f64) / core::f64::consts::TAU;
    // A line is where (r0 − ρ) / thick − (π − θ) / 2π is whole (`Spiral::at`), θ the face's angle, which is the square's less the view's turn: in turns, r0 / thick − 1/2 − the view's turn, less ρ / thick, plus the square's angle.
    // The part that does not move with ρ, its whole turns taken off, in f64: r0 / thick is the weeks on the face and the slide's, which an f32 would round to a step of the line a drag could see.
    let turn = sp.r as f64 / sp.thick as f64 + c.slide / WEEK - 0.5 - view;
    let turn = (turn - floor(turn)) as f32;
    // One ray: the day in view's first moment, its angle on the face and then on the square.
    let ray = core::f64::consts::PI - (sp.day_start - sp.at) / WEEK * core::f64::consts::TAU + view * core::f64::consts::TAU;
    // The grounds' light as the quadratic in w thru its values at w = 0, 1/2 and 1 (Lagrange's): the shade is a tanh of a line in w, and over a quarter of the plane's code the quadratic is within a thousandth of white of it for the brightest plane, far under that for a dark one.
    let plane = codes(c.theme[theme::PLANE as usize]);
    let (l0, lh, l1) = (shade(plane, 0.), shade(plane, 0.5), shade(plane, 1.));
    let ground = [l0, core::array::from_fn(|k| -3. * l0[k] + 4. * lh[k] - l1[k]), core::array::from_fn(|k| 2. * l0[k] - 4. * lh[k] + 2. * l1[k])];
    let line = codes(c.theme[theme::RING as usize]).map(|v| (65535 - dark(v)) as u16);
    WeekSpiral {
        hole: sp.hole,
        rim: sp.r,
        edge: d as f32 * 0.5,
        turn,
        per_thick: sp.per_thick,
        ray: (libm::cos(ray) as f32, libm::sin(ray) as f32),
        width: (1 << LINE_HALF_LOG2) as f32,
        line: [line[0], line[1], line[2], 0xFFFF >> DAY_ALPHA_LOG2],
        ground,
    }
}

/// A straight line's pixels on the square (`d` a side): along the unit direction `u` from the square's centre, from `lo` to `hi` pixels out, `half` pixels to each side and the edge's half pixel more. `put(i, s)` for each such pixel, `i` its index and `s` its signed distance from the line.
/// The ink's lines (the marks, a month's and a year's rays), each over its own box alone: the fill draws every other line.
fn along(d: usize, (ux, uy): (f32, f32), lo: f32, hi: f32, half: f32, mut put: impl FnMut(usize, f32)) {
    if hi <= lo {
        return;
    }
    let r = d as f32 * 0.5;
    let reach = half + 1.;
    // The line's box on one axis, a pixel past its reach.
    // WHY the two bounds: the box is cut to the square's own rows and columns; a line ends at the rim, inside the square by the names' ring, but on a face a few pixels across the reach alone passes the square's edge, and an index past it would write outside the square.
    let span = |u: f32| {
        let (a, b) = (r + u * lo, r + u * hi);
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        (((a - reach) as i64).max(0) as usize, ((b + reach) as i64 + 1).min(d as i64) as usize)
    };
    let ((x0, x1), (y0, y1)) = (span(ux), span(uy));
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
            let t = dx * ux + dy * uy;
            if t < lo || t > hi {
                continue;
            }
            put(y * d + x, dx * uy - dy * ux);
        }
    }
}

/// The face's ink into `px` (`d` a side, cleared) at the view's turn: everything in front of the fill, front to back. The hole's numbers, the day names, the dates, the mark and now's, a month's and a year's thicker rays.
pub fn ink(px: &mut [u64], d: usize, (tc, ts): (f32, f32), c: &Chart, glyphs: &mut Glyphs) {
    let r = d as f32 * 0.5;
    let hair = hair(d);
    let sp = Spiral::new(c.now + c.shift, c.zone, d, c.turns, c.slide);
    let viewed = day_of(sp.at, c.zone);
    // The hole names the day a lift would settle on: the slide's nearest whole week on from the moment in view (`snap_slide`), so a drag in or out shows where it will land.
    let (year, month, day) = civil(viewed + 7 * libm::round(c.slide / WEEK) as i64);
    let (text, line, lit) = (opaque(codes(c.theme[theme::TEXT as usize])), opaque(codes(c.theme[theme::RING as usize])), opaque(codes(c.theme[theme::LIT as usize])));

    // Face point to the square's pixels.
    let to_square = |fx: f32, fy: f32| (r + (fx - r) * tc - (fy - r) * ts, r + (fx - r) * ts + (fy - r) * tc);

    let (white, black) = (opaque([1.; 3]), opaque([0.; 3]));
    let dd = d as i64;

    // The hole's numbers, the theme's text colour: the day at 2^-1 of the hole's diameter, the month at half that above it, as the clock corner writes it (owner, 2026-11-10, and 2026-12-08: "Used the short name for Arabic for the month, not a decimal count"): its dozenal digit, months counted from Zil, in base twelve, else its three letters.
    // The year under the day at the month's size, in the person's base (owner, 2026-12-11: "We need the year in the calendar"): the year of the day the hole names, so it changes as the view crosses a year.
    let em = sp.hole;
    let mut b = [0u8; fmt::OUT];
    let day_s = fmt::number((day as i64) << 16, 0, 0, c.base, &mut b);
    let mut b2 = [0u8; 4];
    let month_s: &str = if c.base == 12 { char::from_u32(0x10 + month - 1).unwrap().encode_utf8(&mut b2) } else { MONTHS[month as usize - 1].1 };
    let mut b3 = [0u8; fmt::OUT];
    let year_s = fmt::number(year << 16, 0, 0, c.base, &mut b3);
    // The year's size: the month's, or the largest that keeps its run's lower corners 2^-4 of the hole's radius inside the hole's edge, whichever is smaller.
    // WHY the lesser of two sizes: a layout's fit and no guard. A run's width goes with the base (a dozenal digit is an em wide, so a year's four at the month's size span the hole's whole diameter, on a line where its chord is 1.3 radii), and no one size fits every base.
    // In hole radii, the corners at (W s / 2, YEAR_OFF + 0.36 s), W the run's width at one em and 0.36 em half a capital's height (the baseline's place below): on the circle of radius q where (W² / 4 + 0.36²) s² + 2 · 0.36 · YEAR_OFF · s + YEAR_OFF² − q² = 0. YEAR_OFF is less than q, so one root is positive, and that is the size.
    let year_w = glyphs.width(year_s, 1.);
    let q = 1. - 1. / (1 << 4) as f32;
    let (qa, qb, qc) = (year_w * year_w * 0.25 + 0.36 * 0.36, 0.36 * YEAR_OFF, YEAR_OFF * YEAR_OFF - q * q);
    let fit = (sqrtf(qb * qb - qa * qc) - qb) / qa;
    let year_size = em * if fit < 0.5 { fit } else { 0.5 };
    for (s, size, cy) in [(day_s, em, r + em * DAY_OFF), (month_s, em * 0.5, r - em * MONTH_OFF), (year_s, year_size, r + em * YEAR_OFF)] {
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

    let ma = 1. / (1 << MONTH_ALPHA_LOG2) as f32;
    // A coverage as a 16-bit field, floored by the cast, which stops at the marker for one whole.
    let a16 = |v: f32| (v * 65536.) as u16 as u32;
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
    let widest = DAYS.iter().fold(0f32, |w, n| {
        let v = glyphs.width(n.0, size);
        if v > w { v } else { w }
    });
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
    // The dates on the wedges of the weeks ahead and the week behind, each curved along the middle of its turn's band, white on the black; the wedge a month begins in names the month after its date, as long a name as its arc holds.
    let size = sp.thick * 0.5;
    // The days on the face: the week behind the rim to the hole's turn, moved by the slide's days.
    let o = floor(c.slide / DAY) as i64;
    let days = (o - 7)..(o + (7. * c.turns) as i64 + 7);
    for k in days.clone() {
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
                let i = y as usize * d + x as usize;
                px[i] = under(px[i], cover(white, a));
            }
        });
    }

    // The ink's lines, each along its own direction on the square: the face's angle θ (clockwise from the top) turned by the view.
    let out = |theta: f32| {
        let (sn, cs) = (sinf(theta), cosf(theta));
        (sn * tc + cs * ts, sn * ts - cs * tc)
    };
    // WHY the two bounds on a line's radii: the spiral lies between the hole and the rim, and a band at either end of the face is cut by one of them; the two grounds lie in front of everything on the spiral, so a line stops where they start.
    let cut = |lo: f32, hi: f32| (if lo > sp.hole { lo } else { sp.hole }, if hi < sp.r { hi } else { sp.r });
    // A mark thru the band whose outer edge is `outer`: a hair of `colour` in a band of black three hairs wide, one layer.
    let mut mark = |theta: f32, outer: f32, colour: u64| {
        let (lo, hi) = cut(outer - sp.thick, outer);
        along(d, out(theta), lo, hi, 1.5 * hair, |i, s| {
            let (cw, cb) = (band(s, -0.5 * hair, 0.5 * hair), band(s, -1.5 * hair, 1.5 * hair));
            if cb > 0. {
                // The two parts as counts of 65536ths (tide.rs's now bar has the reckoning that they come to at most 65536).
                let a = |v: f32| (v * 65536.) as u32;
                px[i] = under(px[i], share(colour, a(cw), black, a(cb - cw)));
            }
        });
    };
    // The mark, straight down from the rim thru the outermost band; and now itself, when the view has moved off it, in the lit colour thru now's own band.
    mark(core::f32::consts::PI, sp.r, white);
    if c.shift != 0. || c.slide != 0. {
        mark(sp.angle(c.now), sp.radius(c.now), lit);
    }
    // The rays where a month or a year begins, across that day's band: thicker and stronger than the fill's ray under them (twice a hair at 2^-1, a year's four hairs whole).
    for k in days.start..days.end + 1 {
        let (_, m, dm) = civil(viewed + k);
        if dm != 1 {
            continue;
        }
        let t = sp.day_start + k as f64 * DAY;
        let (w, alpha) = if m == 1 { (4., 1.) } else { (2., ma) };
        let (lo, hi) = cut(sp.radius(t) - sp.thick, sp.radius(t));
        along(d, out(sp.angle(t)), lo, hi, 0.5 * w * hair, |i, s| {
            let cov = band(s, -0.5 * w * hair, 0.5 * w * hair) * alpha;
            if cov > 0. {
                px[i] = under(px[i], cover(line, a16(cov)));
            }
        });
    }
}

/// The whole face on the CPU into `px` (`d` a side, cleared): the ink, then the fill under it at every pixel of the circle (`WeekSpiral::px`, the sum the display's GPU runs), in the stripes `stripes` makes (ferros_puck `Stripes`: the device's workers, or the caller's thread alone).
/// For a display that takes no fill, and the host's pictures.
pub fn paint(px: &mut [u64], d: usize, turn: (f32, f32), c: &Chart, glyphs: &mut Glyphs, stripes: Stripes) {
    ink(px, d, turn, c, glyphs);
    let f = fill(c, d, turn);
    let k = f.consts(1.);
    let r = d as f32 * 0.5;
    let base = px.as_mut_ptr() as usize;
    // Past the circle's edge and a pixel, nothing: the display trims it.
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
                if dx * dx + dy * dy > edge2 {
                    continue;
                }
                rows[i] = under(rows[i], f.px(&k, dx, dy));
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

    /// The tap back to now from a century away (owner, 2026-12-10: "If it's 100 years out it'll still be pretty dang quick"): the shift halves a shown frame, never past its target, and lands within half a pixel of the Pro's 1344-pixel rim in 26 frames; from a week away in 13.
    #[test]
    fn a_settle_from_a_century_lands_in_26_frames() {
        for (from, frames) in [(100. * 365.25 * DAY, 26), (WEEK, 13)] {
            let (mut pose, mut n) = ((from, 0., 8.), 0);
            loop {
                let (next, landed) = settle(pose, (0., 0., 8.), 1, 1344);
                assert!(next.0 >= 0. && next.0 < pose.0, "frame {n}: {} to {}", pose.0, next.0);
                pose = next;
                n += 1;
                if landed {
                    break;
                }
            }
            assert_eq!(n, frames, "from {from} s");
        }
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

    /// The fill's lines lie where the spiral's geometry puts them: whole on the spiral's edge at every time and on a day's first moment at every radius, nothing in the middle of a wedge, whatever the view's turn, slide and span.
    #[test]
    fn the_fill_draws_the_spiral_and_the_rays_where_the_geometry_puts_them() {
        let theme = [0xE8EEF8, 0x9AA4B4, 0x1C222C, 0x4E5A6C, 0x40C0FF];
        for (d, turns, slide, shift, turn) in [(1344usize, 4f32, 0f64, 0f64, 0f32), (1344, 5.3, 0.37 * WEEK, 6000., 0.4), (650, 1.2, -1.6 * WEEK, -3.3e5, -2.1), (2046, 17., 0., 9.9e6, 3.)] {
            let c = Chart { now: 1.8e9, shift, slide, turns, zone: -28800, base: 12, theme };
            let (tc, ts) = (libm::cosf(turn), libm::sinf(turn));
            let f = fill(&c, d, (tc, ts));
            let k = f.consts(1.);
            let sp = Spiral::new(c.now + c.shift, c.zone, d, c.turns, c.slide);
            // A point of the face at radius rho and the face's angle theta, from the square's centre.
            let at = |rho: f32, theta: f32| {
                let (fx, fy) = (rho * libm::sinf(theta), -rho * libm::cosf(theta));
                (fx * tc - fy * ts, fx * ts + fy * tc)
            };
            // The lines' light on black at a point: 0 off every line, the line's own (its red lane, premultiplied) on one.
            let light = |(x, y): (f32, f32)| 0xFFFF - (f.px(&k, x, y) >> 32 & 0xFFFF);
            let whole = f.line_light()[0] as u64;
            let (mut on_spiral, mut on_ray, mut off) = (0, 0, 0);
            for n in 0..2000 {
                let t = sp.at + (n as f64 * 0.0137 - 1.) * WEEK;
                let rho = sp.radius(t);
                // Clear of the hole's edge and the rim, whose circles are lines of their own.
                if rho < sp.hole + 4. || rho > sp.r - 4. {
                    continue;
                }
                let got = light(at(rho, sp.angle(t)));
                assert!(got + 2 >= whole, "d {d} turns {turns}: the spiral's edge at week {} is not on the fill's line: {got} of {whole}", (t - sp.at) / WEEK);
                on_spiral += 1;
                // Half a band inward, at a day's first moment: on a ray; at its noon: on nothing.
                let day = sp.day_start + libm::floor((t - sp.day_start) / DAY) * DAY;
                let mid = sp.radius(day) - 0.5 * sp.thick;
                if mid > sp.hole + 4. && mid < sp.r - 4. {
                    let got = light(at(mid, sp.angle(day)));
                    assert!(got + 2 >= whole, "d {d} turns {turns}: a day's first moment is not on a ray: {got} of {whole}");
                    on_ray += 1;
                    let noon = day + 0.5 * DAY;
                    let rho = sp.radius(noon) - 0.5 * sp.thick;
                    // Where a wedge is wide enough to have a middle: half its arc past the half width.
                    if rho > sp.hole + 4. && rho < sp.r - 4. && rho * WEDGE > 4. && sp.thick > 4. {
                        assert_eq!(light(at(rho, sp.angle(noon))), 0, "d {d} turns {turns}: the middle of a wedge is lit");
                        off += 1;
                    }
                }
            }
            // Enough of each kind was tried at every span (the fewest at a span of little more than a week, which has few bands to stand in).
            assert!(on_spiral > 32 && on_ray > 8 && off > 8, "d {d} turns {turns}: {on_spiral} {on_ray} {off} points tried");
        }
    }

    /// The whole face on the CPU is the ink with the fill under it: `paint` lays nothing else.
    #[test]
    fn the_whole_face_is_the_ink_on_the_fill() {
        let mut glyphs = Glyphs::with_arena(ferros_glyphs::FONT, 1 << 15).unwrap();
        let c = Chart { now: 1.8e9, shift: 5.5 * DAY, slide: 0.2 * WEEK, turns: 4.4, zone: 3600, base: 10, theme: [0xE8EEF8, 0x9AA4B4, 0x1C222C, 0x4E5A6C, 0x40C0FF] };
        let (d, turn) = (300usize, (libm::cosf(0.7), libm::sinf(0.7)));
        let (mut whole, mut inked) = (alloc::vec![0u64; d * d], alloc::vec![0u64; d * d]);
        paint(&mut whole, d, turn, &c, &mut glyphs, ferros_puck::one);
        ink(&mut inked, d, turn, &c, &mut glyphs);
        let f = fill(&c, d, turn);
        let k = f.consts(1.);
        let r = d as f32 * 0.5;
        let mut lettered = 0;
        for y in 0..d {
            for x in 0..d {
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                let i = y * d + x;
                lettered += (inked[i] != 0) as usize;
                let want = if dx * dx + dy * dy > (r + 1.) * (r + 1.) { inked[i] } else { under(inked[i], f.px(&k, dx, dy)) };
                assert_eq!(whole[i], want, "at {x},{y}");
            }
        }
        assert!(lettered > 1000, "{lettered} inked pixels");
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
