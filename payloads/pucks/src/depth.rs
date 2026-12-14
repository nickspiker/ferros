//! The depth puck (owner, 2026-12-02: "I'd do an 8x8 and just normalize it. then center it inside the circle. put the min dist up above in the arc the 8x8 doesn't draw in and max dist in the bottom arc"; the ranger grouped under the camera: "it's 'seeing' in a sense").
//!
//! - **Data path**: the camera driver's ranging session (docs/CAMERA.md "The laser ranger": RANGE_OPEN, RANGE_FRAME, RANGE_CLOSE) thru the `camera` right, asked: ST's VL53L8CX on the main module, 8 x 8 zones at 8 frames a second.
//! - **Refresh**: only while its circle is shown: the session opened as it shows (the ranger's boot, its firmware's download, takes about 1.4 s), at 1 frame a second while the circle is small and 8 while it is large (owner, 2026-12-03: "if we lower it to 1hz unless we're focused on the puck"; the ranger sleeps between frames, so its cost follows the rate), each frame taken as it lands (the driver holds the call until then), the session closed as it hides, which powers the module down.
//! - **Face**: the square inside the circle holds the 64 zones, one variable a colour channel (owner, 2026-12-03: "distance should be green, confidence blue and red return strength"): green by nearness between the frame's nearest (bright) and farthest (dark), blue by the chip's range sigma (bright within a few mm), red by the return's strength (the signal rate a SPAD, lit even where the chip rejects the range); the nearest distance in the arc above the square and the farthest in the arc below, in metres in the device base.
//! - **Integration**: 16 ms a frame while small and 24 ms while large (ST's default 5; the range on dark targets grows about with its square root), within what keeps the rate.
//! - **A camera open** (Lumis) takes the module back: the session ends and the last frame stays until the circle shows again.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "common.rs"]
mod common;

use ferros_puck::fmt;
use ferros_puck::square::{cover, solid, under, words};
use ferros_sys::{call, cap, ERR};

/// The `camera` right: the second asked slot, after `puck`.
const S_CAMERA: u64 = ferros_sys::kist::asked(1);
/// The camera driver's ranging ops (payloads/camera).
const RANGE_OPEN: u8 = 14;
const RANGE_FRAME: u8 = 15;
const RANGE_CLOSE: u8 = 16;
/// The most zones a frame has, and a RANGE_FRAME reply's length: status, count, temperature, zones, then each zone's distance (i16), status, sigma (u16, mm) and reflectance (u8, percent).
const ZONES: usize = 64;
const REPLY: usize = 5 + 2 + 8 * ZONES;
/// The chip's grid turned onto the glass, in quarter turns clockwise (the owner, 2026-12-03, on the first face: "the orientation is off 90 deg"): the ranger sits landscape in the module as the main sensor does, so its rows run along the device's long side.
const TURN: usize = 1;
/// The integration a frame gets, in RANGE_OPEN's units of 4 ms: small 16 ms, large 24 ms.
const INTEGRATION_SMALL: u8 = 4;
const INTEGRATION_LARGE: u8 = 6;

/// One frame as the face draws it: the zones on a side (8 or 4), each zone's distance (mm) and whether it is a good range (ST's status 5 or 9).
#[derive(Clone, Copy)]
struct Depth {
    side: usize,
    mm: [i16; ZONES],
    good: [bool; ZONES],
    /// The chip's error estimate, mm.
    sigma: [u16; ZONES],
    /// The chip's reflectance estimate, percent.
    reflectance: [u8; ZONES],
    /// The return's strength, kcps a SPAD.
    signal: [u16; ZONES],
}

impl Depth {
    fn of(b: &[u8; REPLY]) -> Depth {
        let zones = b[6] as usize;
        let side = if zones == 64 { 8 } else { 4 };
        let mut d = Depth { side, mm: [0; ZONES], good: [false; ZONES], sigma: [0; ZONES], reflectance: [0; ZONES], signal: [0; ZONES] };
        for z in 0..side * side {
            let at = 7 + 8 * z;
            d.mm[z] = i16::from_le_bytes([b[at], b[at + 1]]);
            // ST's valid statuses: 5 (whole confidence), 6 and 9 (half); the rest have no range worth a distance, but their zones still show, red.
            d.good[z] = matches!(b[at + 2], 5 | 6 | 9);
            d.sigma[z] = u16::from_le_bytes([b[at + 3], b[at + 4]]);
            d.reflectance[z] = b[at + 5];
            d.signal[z] = u16::from_le_bytes([b[at + 6], b[at + 7]]);
        }
        d
    }

    /// The nearest and farthest good range, none when no zone has one.
    fn span(&self) -> Option<(i16, i16)> {
        let mut r: Option<(i16, i16)> = None;
        for z in (0..self.side * self.side).filter(|&z| self.good[z]) {
            let m = self.mm[z];
            r = Some(r.map_or((m, m), |(a, b)| (a.min(m), b.max(m))));
        }
        r
    }
}

/// A distance in mm as metres in the device base, two places.
fn metres(mm: i16, b: &mut [u8; fmt::OUT]) -> &str {
    let base = ferros_sys::device_base() & 0x7F;
    fmt::number(mm as i64 * 65536 / 1000, 2, fmt::unit::METRE, base, b)
}

/// The face into `px` (`d` × `d`, cleared), turned by `turn`, front to back: the two distances, the zones, the plane.
/// A distance in mm as a count in the device base, no unit (the cells' numbers).
fn count(mm: i16, b: &mut [u8; fmt::OUT]) -> &str {
    let base = ferros_sys::device_base() & 0x7F;
    fmt::number(mm as i64 * 65536, 0, fmt::unit::NONE, base, b)
}

/// The chip's zone at the screen's cell (cv down, cu across), the chip's rows turned `TURN` quarters clockwise onto the glass.
fn zone_at(side: usize, cu: usize, cv: usize) -> usize {
    let (r, c) = match TURN & 3 {
        0 => (cv, cu),
        1 => (side - 1 - cu, cv),
        2 => (side - 1 - cv, side - 1 - cu),
        _ => (cu, side - 1 - cv),
    };
    r * side + c
}

fn face(px: &mut [u64], d: usize, turn: (f32, f32), depth: Option<&Depth>, large: bool, glyphs: &mut ferros_glyphs::Glyphs) {
    let th = ferros_sys::theme::current();
    let r = d as f32 * 0.5;
    // The square inside the circle, its corners a 32nd in from the rim: its half side.
    let half = r * core::f32::consts::FRAC_1_SQRT_2 * (1. - 1. / (1 << 5) as f32);
    let (tc, ts) = turn;
    // A point of the face's own frame (u right, v down, from the centre) on the square's pixels.
    let at = |u: f32, v: f32| (r + tc * u - ts * v, r + ts * u + tc * v);
    let span = depth.and_then(|x| x.span());
    // The arcs' words: half the arc's depth high, at its middle.
    let arc = r - half;
    let size = arc * 0.5;
    if let Some((near, far)) = span {
        let mut b = [0u8; fmt::OUT];
        let (x, y) = at(0., -(half + arc * 0.5));
        words(px, d, glyphs, x, y, size, turn, th.text, 0xFFFF, metres(near, &mut b));
        let mut b = [0u8; fmt::OUT];
        let (x, y) = at(0., half + arc * 0.5);
        words(px, d, glyphs, x, y, size, turn, th.text2, 0xFFFF, metres(far, &mut b));
    } else {
        // Nothing ranged yet (the ranger booting, or the camera holding the module): an ellipsis above.
        let (x, y) = at(0., -(half + arc * 0.5));
        words(px, d, glyphs, x, y, size, turn, th.text2, 0xFFFF, "\u{2026}");
    }
    // The numbers (owner, 2026-12-03: "show the mm in each square when full/center only"): large, each cell's millimetres at its middle; small, one number in the middle, the mean of the centre four zones; a zone with no valid range has none.
    // Each cell's colour, for its number's ink and its fill alike (`rgb`, G#RRGGBB VSF RGB codes; u32::MAX a zone off the grid).
    let rgb: [u32; ZONES] = match (depth, span) {
        (Some(dp), Some((near, far))) => {
            let side = dp.side;
            // WHY the floor: a frame whose good zones are all one distance has no spread, and the grey's divisor would be 0.
            let spread = (far - near).max(1) as f32;
            core::array::from_fn(|z| {
                if z >= side * side {
                    return u32::MAX;
                }
                // One variable a channel (the owner, 2026-12-03: "distance should be green, confidence blue and red return strength"), each a VSF RGB code up to the theme's white:
                // green by nearness (the frame's nearest bright, its farthest dark; none without a valid range);
                // blue by confidence (the chip's range sigma: bright at 4 mm or under, dark at 32 mm or over, on the C∞ sigmoid of its log; none without a valid range);
                // red by the return's strength (the signal rate a SPAD, on its log: dark under 1 kcps, bright at 4096 and over), lit whether or not the chip accepted the range, so a weak return shows dim red where it once showed nothing.
                // Each channel at most the theme's white code (the owner, 2026-12-03: "it appears you are exceeding white"): a cell is never brighter than the deck's own white.
                let top = ((th.text >> 16 & 0xFF).max(th.text >> 8 & 0xFF).max(th.text & 0xFF)) as f32;
                let green = if dp.good[z] { top * (1. - (dp.mm[z] - near) as f32 / spread) } else { 0. };
                let blue = if dp.good[z] {
                    let x = 1.5 - libm::log2f(dp.sigma[z].max(1) as f32 * (1. / (1 << 2) as f32));
                    top * (x / libm::sqrtf(1. + x * x) * 0.5 + 0.5)
                } else {
                    0.
                };
                let red = top * libm::log2f(1. + dp.signal[z] as f32) * (1. / 12.);
                (red.min(top) as u32) << 16 | (green as u32) << 8 | blue as u32
            })
        }
        _ => [u32::MAX; ZONES],
    };
    // A number's ink against its cell, each channel inverted at half (owner, 2026-12-03: "Text for each channel when above 127 needs to flip to black. so red-cyan, green-magenta, etc."): a channel over 127 in the cell is 0 in the ink, under it the theme's white.
    let ink = |c: u32| -> u32 {
        let top = ((th.text >> 16 & 0xFF).max(th.text >> 8 & 0xFF).max(th.text & 0xFF)) as u32;
        let flip = |v: u32| if v > 127 { 0 } else { top };
        flip(c >> 16 & 0xFF) << 16 | flip(c >> 8 & 0xFF) << 8 | flip(c & 0xFF)
    };
    if let Some(dp) = depth {
        let side = dp.side;
        let cell = 2. * half / side as f32;
        if large {
            for cv in 0..side {
                for cu in 0..side {
                    let z = zone_at(side, cu, cv);
                    if !dp.good[z] {
                        continue;
                    }
                    let mut b = [0u8; fmt::OUT];
                    let (x, y) = at(-half + (cu as f32 + 0.5) * cell, -half + (cv as f32 + 0.5) * cell);
                    words(px, d, glyphs, x, y, cell * 0.3, turn, ink(rgb[z]), 0xFFFF, count(dp.mm[z], &mut b));
                }
            }
        } else {
            let (mut sum, mut n, mut mix) = (0i32, 0i32, [0u32; 3]);
            for cv in side / 2 - 1..side / 2 + 1 {
                for cu in side / 2 - 1..side / 2 + 1 {
                    let z = zone_at(side, cu, cv);
                    if dp.good[z] {
                        sum += dp.mm[z] as i32;
                        n += 1;
                    }
                    // The four centre cells' colours averaged, for the number's ink.
                    for k in 0..3 {
                        mix[k] += rgb[z] >> (8 * k) & 0xFF;
                    }
                }
            }
            if n > 0 {
                let mut b = [0u8; fmt::OUT];
                let (x, y) = at(0., 0.);
                let c = (mix[2] >> 2) << 16 | (mix[1] >> 2) << 8 | (mix[0] >> 2);
                words(px, d, glyphs, x, y, half * 0.4, turn, ink(c), 0xFFFF, count((sum / n) as i16, &mut b));
            }
        }
    }
    // The zones: each pixel's place in the square's own frame, its zone, that zone's grey by where its distance falls between the nearest and the farthest; a gutter a 16th of a zone round each.
    if let (Some(dp), Some(_)) = (depth, span) {
        let side = dp.side;
        let cell = 2. * half / side as f32;
        let gutter = cell * (1. / (1 << 4) as f32);
        let greys: [u64; ZONES] = core::array::from_fn(|z| if rgb[z] == u32::MAX { 0 } else { solid(rgb[z]) });
        for y in 0..d {
            for x in 0..d {
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                // Back into the face's frame: the turn undone.
                let (u, v) = (tc * dx + ts * dy, -ts * dx + tc * dy);
                if u.abs() >= half || v.abs() >= half {
                    continue;
                }
                let (fu, fv) = ((u + half) / cell, (v + half) / cell);
                let (cu, cv) = (fu as usize, fv as usize);
                // The distance in from the zone's nearer edge, in pixels: inside the gutter, nothing.
                let inset = (fu - cu as f32).min(1. - (fu - cu as f32)).min((fv - cv as f32).min(1. - (fv - cv as f32))) * cell;
                let g = greys[zone_at(side, cu, cv)];
                // The gutter's edge, C¹ over a pixel (ferros_puck `edge`, the signed distance outside it).
                let a = (ferros_puck::draw::edge(gutter - inset) * 65536.) as u16 as u32;
                if g == 0 || a == 0 {
                    continue;
                }
                let i = y * d + x;
                px[i] = under(px[i], cover(g, a));
            }
        }
    }
    // The plane under everything, the whole circle.
    let plane = solid(th.plane);
    for p in px.iter_mut() {
        *p = under(*p, plane);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main(grants: u64, input: u64, input_len: u64) -> ! {
    let link = common::start(grants, input, input_len, false);
    let cam = cap(grants, S_CAMERA);
    let mut last: Option<Depth> = None;
    let draw = |last: &Option<Depth>| {
        if let Some(glyphs) = common::glyphs() {
            common::show_square(link, |px, d, turn| face(px, d, turn, last.as_ref(), common::rt::view().large, glyphs));
        }
    };
    // The ranger answered that it cannot range (the open's `[4]`, its inputs are not in the vault; `[1]`, its boot or a read failed, from the open or a frame): not asked again until the circle has been hidden and is shown again, a person's act (2026-12-07, the Pro: asked again a second on, each ask had the kernel start the camera driver, which ended, six lines a second in the flash log for as long as the circle showed).
    let mut off = false;
    loop {
        let seen = common::rt::bell();
        let v = common::rt::view();
        if v.shown && off {
            draw(&last);
            common::wait(seen, None);
        } else if v.shown {
            draw(&last);
            // The rate by the view: 8 a second while the circle is large (the person looking at it), 1 otherwise; the session opened again at the other rate when the view crosses (the driver restarts a session asked at another rate).
            let hz = |large: bool| if large { 1 << 3 } else { 1 };
            let mut large = v.large;
            let mut r = [0u8; 4];
            let integration = |large: bool| if large { INTEGRATION_LARGE } else { INTEGRATION_SMALL };
            let n = call(cam, &[RANGE_OPEN, hz(large), integration(large)], &mut r);
            // The session's generation (the driver's answer): named in each frame asked and in the close, so this puck never closes a session another client opened in its place.
            let mut generation = if n >= 2 { r[1] } else { 0 };
            off = n != ERR && n >= 1 && matches!(r[0], 1 | 4);
            if n != ERR && n >= 1 && r[0] == 0 {
                let mut after = 0u32;
                let mut b = [0u8; REPLY];
                while common::rt::view().shown {
                    let now_large = common::rt::view().large;
                    if now_large != large {
                        large = now_large;
                        let n = call(cam, &[RANGE_OPEN, hz(large), integration(large)], &mut r);
                        if n == ERR || n < 1 || r[0] != 0 {
                            off = n != ERR && n >= 1 && matches!(r[0], 1 | 4);
                            break;
                        }
                        generation = if n >= 2 { r[1] } else { 0 };
                        after = 0;
                    }
                    let mut m = [RANGE_FRAME, 0, 0, 0, 0, generation];
                    m[1..5].copy_from_slice(&after.to_le_bytes());
                    let n = call(cam, &m, &mut b);
                    if n == ERR || (n as usize) < REPLY || b[0] != 0 {
                        off = n != ERR && n >= 1 && b[0] == 1;
                        break;
                    }
                    after = u32::from_le_bytes([b[1], b[2], b[3], b[4]]);
                    last = Some(Depth::of(&b));
                    draw(&last);
                }
                call(cam, &[RANGE_CLOSE, generation], &mut r);
            }
            // Shown with no session (the open unanswered or refused for another module's camera, or the frames answered "no session": the camera driver starts on demand and ends with its last client, so a stow's restart or another client's close can take the session from under this puck; 2026-12-03, twice it then waited for a view change that never came): asked again a second on, a deadline for a failed call, not a poll. A view that moves wakes it sooner. Not when the ranger said it cannot range (`off`): then the next pass waits for the view alone.
            if !off {
                common::wait(seen, common::rt::eagle_now().map(|t| t + ferros_puck::OSC));
            }
        } else {
            off = false;
            common::wait(seen, None);
        }
    }
}

// The entry and its image header (ferros_sys::entry!), its heap growing as it runs (docs/NO-CEILINGS.md).
ferros_sys::entry!(payload_main, grows ferros_sys::HEAP_DEVICE, starts common::HEAP_START_LOG2);
