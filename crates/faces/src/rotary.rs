//! The rotary readout (owner, 2026-11-28: "would be nice to get some rotary goodness around the temp readout, magnetic strength, stuff like that"): one face for every gauge-like puck, a value as an arc round the rim and as a number in the middle.
//! The battery is its first reader; the timer, the thermometer's dial and the compass's field-strength ring are to share it.
//!
//! - **The track**: three quarters of the circle near the rim, open at the bottom, dim.
//! - **The fill**: from the track's start to the value's angle, in the face's colour, with a short needle across the track at the value.
//! - **The second value** (optional): a thin arc inside the track on the same scale (a trail, a target, a second reading).
//! - **The numbers**: the value large in the middle, its notes smaller under it, each in the person's base (`NUMBER`); or words in its place (`label`) for a reading a number cannot write (the timer's h:mm:ss).
//! - **The angle** is a C² function of the value (`turns`): linear over the range, and past either end it runs on into the gap along a tanh, never reaching the gap's middle, so a value outside the range is still seen moving.

use crate::{u, TEXT, TEXT2};
use ferros_puck::{q14, turn_q16, Colour, Full, Writer};

/// The track's share of a turn (three quarters), and the gap at the bottom (the rest).
pub const TRACK: f32 = 0.75;
pub const GAP: f32 = 1. - TRACK;
/// How far past either end of the range the fill can run, as a share of a turn: half the gap, so its far end stays on its own side of the gap's middle (in f32 a value far enough out lands on the middle itself, as tanh rounds to 1), never round onto the track's start.
const RUN: f32 = GAP * 0.5;
/// The track's radius and width, the second value's, and the needle's ends and half-width, as fractions of the circle's radius.
pub const R_TRACK: f32 = 0.8;
const W_TRACK: f32 = 0.1;
const R_SECOND: f32 = 0.68;
const W_SECOND: f32 = 1. / (1 << 5) as f32;
const NEEDLE: (f32, f32) = (0.7, 0.92);
const W_NEEDLE: f32 = 1. / (1 << 6) as f32;

/// A smaller number under the large one (a reading beside the main one: the battery's current and temperature).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Note {
    pub value: f32,
    pub places: u8,
    /// `ferros_puck::fmt::unit`.
    pub unit: u8,
}

/// What the face shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rotary<'a> {
    /// The reading; None before the first, when the track alone is drawn.
    pub value: Option<f32>,
    /// The range the track spans, lo at its start and hi at its end; lo < hi is the caller's (an empty range divides by zero, and the fill and needle come out at the track's start).
    pub lo: f32,
    pub hi: f32,
    /// A second value on the same scale, drawn as a thin arc inside the track.
    pub second: Option<f32>,
    /// Which way the value runs: clockwise from the lower left (a gauge's way), or counterclockwise from the lower right.
    pub clockwise: bool,
    /// The track's share of a turn: `TRACK` (three quarters, a gauge) or 1 (a whole circle, the timer's ring).
    pub track: f32,
    /// The large number's unit (`ferros_puck::fmt::unit`) and its places after the point.
    pub unit: u8,
    pub places: u8,
    /// The fill's and the needle's colour (`TEXT` for a plain reading; a puck tints a state, as the battery its charging).
    pub colour: Colour,
    /// The smaller numbers under the large one, top first; each carries one more place in focus.
    pub notes: &'a [Note],
    /// Words in the middle in place of the large number (the value still sets the fill): a reading `NUMBER` cannot write, as the timer's h:mm:ss in the person's base (ferros_puck::fmt `duration`).
    pub label: Option<&'a str>,
}

/// The fill's length in turns from the track's start for `x`, the value as a share of its range (0 at lo, 1 at hi): x · TRACK on [0, 1]; past hi, TRACK + RUN · tanh((x − 1) · TRACK / RUN), and below lo, RUN · tanh(x · TRACK / RUN).
/// The joins are C² (the GUI continuity rule asks C¹): at each, value and slope match (tanh(0) = 0, tanh′(0) = 1, so the slope is TRACK on both sides) and so does the second derivative (tanh″(0) = 0, the line's is 0).
/// Bounded by its own form, not by a clamp: in (−RUN, TRACK + RUN), reaching the bound itself only once f32's tanh rounds to 1, so the fill is at most 7/8 of a turn and its Q16 sweep (57344 at most) fits a u16.
pub fn turns(x: f32) -> f32 {
    turns_on(x, TRACK)
}

/// `turns` for a face whose track spans `track` of a turn (the timer's whole circle, 1): the same form with the track's share in place of TRACK, the run past either end still RUN.
pub fn turns_on(x: f32, track: f32) -> f32 {
    if x > 1. {
        track + RUN * libm::tanhf((x - 1.) * (track / RUN))
    } else if x < 0. {
        RUN * libm::tanhf(x * (track / RUN))
    } else {
        x * track
    }
}

/// Where the value starts and which way it runs: the angle the track starts at (a turn clockwise from the circle's up), and which way the value runs (+1 clockwise, −1 counterclockwise).
/// The start is linear in the track's share, so a track can take any share without a step: three quarters start at the gap's edges (clockwise the lower left, 0.625; counterclockwise the lower right, 0.375), a whole circle starts at the top either way (1 ≡ 0, and 0), the way a timer's ring runs (owner, 2026-11-28: "needs to be a continuous circle too, not a top gauge").
fn start(clockwise: bool, track: f32) -> (f32, f32) {
    if clockwise { (1.5 * track - 0.5, 1.) } else { (1.5 - 1.5 * track, -1.) }
}

/// The point at turn `a` (clockwise from the circle's up) and radius r, in Q14.
fn at(a: f32, r: f32) -> (i16, i16) {
    let th = a * core::f32::consts::TAU;
    (q14(r * libm::sinf(th)), q14(-r * libm::cosf(th)))
}

/// An arc from the track's start along the value's way for `len` turns (negative: back past the start), with a disc at the start as wide as the band: as `len` shrinks to 0 the arc's round end shrinks onto that disc, so nothing vanishes at once at the range's bottom (the arc op draws nothing for a sweep of 0).
fn from_start(w: &mut Writer, a0: f32, dir: f32, len: f32, r: f32, width: f32, c: Colour) -> Result<(), Full> {
    let end = a0 + dir * len;
    // The arc op runs clockwise from `from` for `sweep`: the earlier of the two ends (clockwise) is where it starts, and the distance between them its length. This orders the two ends, it bounds nothing: both ends move smoothly with the value, and so does the band between them.
    let (from, sweep) = if end >= a0 { (a0, end - a0) } else { (end, a0 - end) };
    w.arc(0, 0, u(r), u(width), turn_q16(from as f64), sweep_q16(sweep), c)?;
    let (x, y) = at(a0, r);
    w.disc(x, y, u(width * 0.5), c)?;
    Ok(())
}

/// The label's height, a fraction of the radius: a little under the number's, so the widest reading the timer writes (h:mm:ss with two hour digits, eight glyphs) stays inside the track's inner edge.
const LABEL: f32 = 0.2;

/// The value as Q16 of its unit, as `NUMBER` takes it.
fn q16(v: f32) -> i64 {
    (v * (1 << 16) as f32) as i64
}

/// A sweep in turns as the arc op's u16 of Q16. WHY the bound: a whole turn is 65536 in Q16, one past the u16, so a whole-circle track's full ring (the timer at its time set) is drawn as 65535, short of the turn by a 65536th, under a pixel on any panel; everything else is under a turn by its own form (`turns_on`: at most track + RUN, under 1 for the gauges' three quarters, and the timer's share never passes 1).
fn sweep_q16(sweep: f32) -> u16 {
    (sweep * 65536.).min(65535.) as u16
}

pub fn face(w: &mut Writer, r: &Rotary, focus: bool) -> Result<(), Full> {
    let (a0, dir) = start(r.clockwise, r.track);
    let share = |v: f32| (v - r.lo) / (r.hi - r.lo);
    match (r.label, r.value) {
        (Some(s), _) => {
            w.text(0, q14(0.02), u(LABEL), TEXT, s)?;
        }
        (None, Some(v)) => {
            w.number(0, q14(0.02), u(0.24), TEXT, q16(v), r.places, r.unit)?;
        }
        (None, None) => {}
    }
    for (k, n) in r.notes.iter().enumerate() {
        w.number(0, q14(0.32 + 0.16 * k as f32), u(0.1), TEXT2, q16(n.value), n.places + focus as u8, n.unit)?;
    }
    if let Some(v) = r.value {
        let len = turns_on(share(v), r.track);
        let a = a0 + dir * len;
        w.capsule(at(a, NEEDLE.0), at(a, NEEDLE.1), u(W_NEEDLE), r.colour)?;
        from_start(w, a0, dir, len, R_TRACK, W_TRACK, r.colour)?;
    }
    if let Some(s) = r.second {
        from_start(w, a0, dir, turns_on(share(s), r.track), R_SECOND, W_SECOND, TEXT2)?;
    }
    // In focus, the range's quarters as ticks outside the track.
    if focus {
        for k in 0..=4 {
            let a = a0 + dir * r.track * k as f32 * 0.25;
            w.capsule(at(a, R_TRACK + W_TRACK * 0.5 + 0.03), at(a, R_TRACK + W_TRACK * 0.5 + 0.08), u(1. / (1 << 7) as f32), TEXT2)?;
        }
    }
    // The track, dim: its share of the turn, clockwise from its clockwise start, whichever way the value runs.
    let (from, _) = start(true, r.track);
    w.arc(0, 0, u(R_TRACK), u(W_TRACK), turn_q16(from as f64), sweep_q16(r.track), TEXT.alpha(1 << 6))?;
    crate::sky(w)?;
    Ok(())
}
