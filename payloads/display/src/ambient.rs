//! The room's light and the display's white (owner, 2026-12-04: "add two options under appearance in addition to the current absolute ODT"; SETTINGS.md "The display's white", COMPOSITOR.md "The room's white").
//!
//! Preference 11 (`PREF_WHITE`) picks one of three: absolute (E at the set stop, as always), the room's white point (a von Kries adaptation from E to the room's white in front of the ODT), or the white point and the white's level ("paper": the white at the illuminance over π, as a sheet of paper in the room, never below the stop the person set).
//!
//! The estimate, on a thread of its own (`thread`), asleep on the light mailbox's sequence word (a push wake at each publish, never a timer): on each new raw sample of the TMD3719 under the glass (the AoC's report, USF type 54; docs/SENSORS.md "The light mailbox"), each channel to gain 8 by its gain, the panel's own light at the sensor taken off (`leak`: the measured leak kernel times what the panel shows in that square centimetre now, at its brightness), then the measured 3 by 4 matrix to VSF RGB (`TO_VSF`), with a weight (`weight`) that lets go toward E where the counts are too few to trust or the light is a filament's.
//! The adaptation, in the render thread's pass (main.rs, where the brightness preference sets the present): the cone gains and the white from `target`, every change taken (present.rs: the present stage's matrix and roll-off, no bake and no app told), applied from the next composed frame; nothing animated, no ramp, no timer, no gate.
//! A window that declares its colour absolute (ferros_sys `window::ABSOLUTE`) keeps E at the set stop (present.rs, the absolute set): the camera's preview, a picture, a video.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use ferros_sys::mailbox::{light, Got, Reader, LIGHT};

/// The 3 by 4 matrix from the raw report's clear, red, green and blue (raw floats 1 to 4, each at gain 8: the count times 2^(8 - g)) to VSF RGB (W/m² per nm thru VSF's Stockman and Sharpe 10° observer), rows R, G, B.
/// Measured 2026-12-04 against the Sekonic C-7000 (keys/husky/cal-2026-12-04/matrix-aoc-report-to-vsf-rgb.txt; docs/SENSORS.md "Illuminants against the Sekonic C-7000"): fitted on an RGB panel's red, green and blue, its fake tungsten (2773 K) and fake daylight (7197 K) and the daylight at 390, 9069, 2385 and 743 lux; the LED and daylight white points within 0.003 in r and g. Not a filament's (the wide channel clips near 74, so the IR term is unfit: the held-out filament at r,g 0.500,0.395 against 0.602,0.340). Model tier, one unit; a per-unit matrix from the vault later.
/// The gain factor is the nominal doubling a step; the daylight series measured 0.21 at gain 8 against 0.25 and 0.09 at gain 7 against 0.125 (clear, relative to gain 10), not used yet.
const TO_VSF: [[f32; 4]; 3] = [
    [4.4253444e-04, -1.3862586e-04, -2.4777741e-04, -4.8675422e-04],
    [-1.2370465e-04, 6.6848583e-05, 9.4128636e-04, 7.5440552e-05],
    [8.8025956e-04, -8.6659061e-04, -1.6050687e-03, 1.5079989e-03],
];

/// The illuminance of E at 1 W/m² per nm (VSF RGB 1, 1, 1): 683 lm/W times the photopic curve's integral, 106.857 nm (CIE 1924 V(λ) at 1 nm). Physics, not a knob. Against the Sekonic's own lux the fit's VSF RGB gives 68000 to 71400 a unit for daylight and LEDs and 80000 for the filament (the 10° observer against the meter's 2°).
const LUX_PER_E: f32 = 683. * 106.857;

/// The panel's leak at the sensor (Cal's grid sweep, 2026-12-04, keys/husky/cal-2026-12-04/grid-sweep-top-stop.txt, the brightness at the top stop, HBM; docs/SENSORS.md "The panel leak map, measured"): per primary, a 16 by 16 grid of 21 px squares on a 21 px pitch, the square (i, j) centred at x `LEAK_X0` + 21 i, y `LEAK_Y0` + 21 j of the 1344 by 2992 glass, each the sum of the raw report's clear, red, green and blue counts over its two samples, in quarter counts at gain 10, with that square alone lit in that primary at the panel's top code.
/// Only the squares within 84 px (four pitches) of the bump's peak (x 425, y 199) are kept: past it nothing read above a quarter count but single-quantum strays (the grid's far 0.5s), which would add their noise to every estimate. Kept 1505 of 1607 quarter counts in red, 1317 of 1407 in green, 330 of 374 in blue.
const LEAK: [[[u16; 16]; 16]; 3] = [
    [
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0, 0, 0, 0, 0, 0, 0, 12, 17, 11, 2, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 28, 42, 34, 74, 20, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 4, 19, 40, 87, 159, 55, 4, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 1, 9, 81, 161, 189, 57, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 11, 46, 103, 109, 19, 0, 8, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 6, 8, 34, 36, 8, 0, 4, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 3, 2, 1, 1, 0, 0, 0, 0, 0],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
    ],
    [
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0, 0, 0, 0, 0, 0, 0, 8, 19, 24, 3, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 7, 36, 74, 30, 16, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 18, 82, 124, 57, 17, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 1, 87, 164, 96, 52, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 8, 15, 5, 68, 136, 40, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 6, 31, 43, 31, 8, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 4, 6, 0, 1, 0, 0, 0, 0],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
    ],
    [
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 2, 8, 5, 9, 1, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 4, 0, 17, 27, 52, 4, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 7, 0, 13, 52, 50, 1, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 1, 16, 25, 7, 7, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 4, 2, 0, 9, 0, 0, 0, 0, 0],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
        [0; 16],
    ],
];
/// Each primary's leak by channel (clear, red, green, blue), summed over the kept squares in the same units as `LEAK`: the share of each square's sum a channel takes (one shape a primary, its channels in these proportions). Red lights clear and red, green all four, blue clear and blue most.
const LEAK_CH: [[u16; 4]; 3] = [[763, 706, 21, 15], [699, 158, 347, 113], [169, 24, 27, 110]];
/// Each primary's kept sum (`LEAK_CH`'s rows' sums).
const LEAK_SUM: [u16; 3] = [1505, 1317, 330];
/// The grid's first square's centre and its pitch, in pixels of the glass it was measured on (`LEAK_GLASS`).
const LEAK_X0: usize = 241;
const LEAK_Y0: usize = 31;
const LEAK_PITCH: usize = 21;
const LEAK_GLASS: (usize, usize) = (1344, 2992);
/// `LEAK`'s units to counts at gain 8: four quarters, two samples, and gain 10 to 8 (2^2).
const LEAK_TO_G8: f32 = 1. / (1 << 5) as f32;
/// The panel's light when the grid was read: high brightness mode, its native top (main.rs `HBM_NITS`).
const LEAK_NITS: f32 = crate::HBM_NITS;

/// The counts' weight (`weight`): a channel's quanta (quarter counts at its own gain, after the leak) through ½(1 + tanh((q − `Q_MID`) / `Q_SCALE`)), each channel's weight multiplied. C∞, no clamp: 0.5 at 16 quanta (4 counts, a quantisation step of 6 percent), 0.98 at 32, 0.02 at 0 and nothing below. The product makes the weakest channel rule (blue, in a warm dim room).
const Q_MID: f32 = (1 << 4) as f32;
const Q_SCALE: f32 = (1 << 3) as f32;
/// The infrared's weight: 1 / (1 + e^((ir − `IR_MID`) · `IR_SLOPE`)) on the AoC's IR ratio, raw float 11 counted from 0 (the owner's note said float 10, which is the report's second copy of the lux; float 11 is the one that rises under a filament). Measured 2026-12-04: 4.5 to 4.9 under the filament at full and its first steps down (2.5 and 0.54 to 0.61 at its dimmest), 1.3 to 1.5 under the fake tungsten LED, under 0.5 under every LED daylight, negative under the red and green panels. So 0.98 at 1.5, 0.5 at 2, 0.02 at 2.5: the matrix holds for every LED and gives way where a filament's IR would bend it, until the bus route gives the IR term. The dimmest filament steps read under it (the ratio is the AoC's, and falls with the light); the wide over clear ratio (2.1 to 6 under the filament, 0.44 to 0.56 under every LED) told them apart at every level and is logged beside it.
const IR_MID: f32 = 2.;
const IR_SLOPE: f32 = (1 << 3) as f32;
/// The paper white's softness at the person's floor and at the top, in stops (`target`): the softplus (x + √(x² + h²)) / 2 that keeps it above the floor and under the top with no kink at either. It lifts the white h/2 (a 16th of a stop) over the floor where the paper white equals it: 500 lux over a floor of 147 cd/m² gives 161, against 159 for the paper alone.
const PAPER_SOFT: f32 = 1. / (1 << 3) as f32;
/// The brightness slider's bottom (preference 3's dimmest, 255): there paper has no floor and a dark room gives a dark screen (owner, 2026-12-04: "I set it to paper and going into a dark room the screen is not black").
const BOTTOM: u8 = u8::MAX;
/// The illuminance's softness at zero, in lux (`target`): a lux of 0 (a dark room) reads as 2^-5 lux (half the softness), a white of 0.01 cd/m², under the panel's lowest code at every brightness, and never 0 itself (the roll-off's gain is atanh of the white's share, which a white of 0 makes 0).
const LUX_SOFT: f32 = 1. / (1 << 4) as f32;
/// At most one console line in this many microseconds (2^20, about a second): the estimate for the Log page.
const SAY_US: u64 = 1 << 20;

/// The newest estimate, as f32 bits: the three cone gains already blended by the weight (L, M, S: the room's white over E's, luminance kept), the illuminance in lux (the AoC's, less the panel's own light; never weighted), the weight. Written by `thread` alone, under `EST_SEQ` (odd while it writes).
static EST: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
static EST_SEQ: AtomicU64 = AtomicU64::new(0);
/// The panel's native peak now (cd/m², f32 bits), set by the render thread with each present: the leak's scale.
pub static PANEL_NITS: AtomicU32 = AtomicU32::new(0);

/// The room as the render thread takes it.
#[derive(Clone, Copy)]
pub struct Est {
    pub gains: [f32; 3],
    pub lux: f32,
    pub weight: f32,
}

/// The newest estimate: E (gains 1, weight 0) until the first.
pub fn est() -> Est {
    loop {
        let s = EST_SEQ.load(Ordering::Acquire);
        if s == 0 {
            return Est { gains: [1.; 3], lux: 0., weight: 0. };
        }
        let f = |i: usize| f32::from_bits(EST[i].load(Ordering::Acquire));
        let e = Est { gains: [f(0), f(1), f(2)], lux: f(3), weight: f(4) };
        if s & 1 == 0 && EST_SEQ.load(Ordering::Acquire) == s {
            return e;
        }
    }
}

fn publish(e: &Est) {
    EST_SEQ.fetch_add(1, Ordering::AcqRel);
    for (i, v) in [e.gains[0], e.gains[1], e.gains[2], e.lux, e.weight].into_iter().enumerate() {
        EST[i].store(v.to_bits(), Ordering::Release);
    }
    EST_SEQ.fetch_add(1, Ordering::AcqRel);
}

/// What the present is set for: the white in 32nds of a stop below the brightest (main.rs `brightness_f`) and the cone gains.
#[derive(Clone, Copy, PartialEq)]
pub struct Target {
    pub v: f32,
    pub gains: [f32; 3],
}

impl Target {
    /// The adaptation, VSF RGB to VSF RGB: into cones (vsf `VSF_RGB2LMS`), each cone scaled by its gain (the room's white over E's, von Kries), back (vsf `LMS2VSF_RGB`). Rows by columns. The identity at gains 1.
    pub fn adapt(&self) -> [[f32; 3]; 3] {
        use vsf::colour::{LMS2VSF_RGB, VSF_RGB2LMS};
        // Both column-major: element (row r, column c) at c · 3 + r.
        core::array::from_fn(|i| core::array::from_fn(|j| (0..3).map(|k| LMS2VSF_RGB[k * 3 + i] * self.gains[k] * VSF_RGB2LMS[j * 3 + k]).sum()))
    }
}

/// The present's target for white preference `mode` and brightness `b` (preference 3) under the newest estimate:
/// - absolute (0): the set stop, no adaptation;
/// - colour (1): the set stop, the estimate's gains;
/// - paper (2): the gains, and the white at the illuminance over π (500 lux about 160 cd/m²) all the way down, as a sheet of paper in the room (owner, 2026-12-04: "I set it to paper and going into a dark room the screen is not black"). The level is not weighted: the AoC's lux (raw float 0) reads in the dark where the channel counts are quarter-count noise, and only the colour tapers to E. The slider is a floor only where the person raised it above the bottom: s = s_set + softplus(s_paper − s_set) in stops, then under the brightest white by r · tanh(d / r), r the stops from the floor to the top, C∞ at both; at the bottom stop no floor, s = −softplus(−s_paper), under the top alone.
pub fn target(mode: u8, b: u8) -> Target {
    if mode == ferros_sys::WHITE_ABSOLUTE {
        return Target { v: b as f32, gains: [1.; 3] };
    }
    let e = est();
    if mode != ferros_sys::WHITE_PAPER {
        return Target { v: b as f32, gains: e.gains };
    }
    let top = crate::brightness_f(0.).0;
    // WHY the smooth positive part: the lux less the panel's own light can be under 0 (the leak's model over the AoC's), which has no logarithm; (x + √(x² + h²)) / 2 is the lux where it is well above `LUX_SOFT` and goes toward 0 smoothly under it, never reaching it.
    let lux = (e.lux + libm::sqrtf(e.lux * e.lux + LUX_SOFT * LUX_SOFT)) * 0.5;
    let s_paper = libm::log2f(lux * (1. / core::f32::consts::PI) / top);
    let soft = |x: f32| (x + libm::sqrtf(x * x + PAPER_SOFT * PAPER_SOFT)) * 0.5;
    if b == BOTTOM {
        return Target { v: soft(-s_paper) * (1 << 5) as f32, gains: e.gains };
    }
    let s_set = -(b as f32) * (1. / (1 << 5) as f32);
    let d = soft(s_paper - s_set);
    let room = -s_set;
    // WHY the test: at the top stop there is no room above it (r = 0, a division by zero); r · tanh(d / r) goes to 0 there, which is what this gives.
    let up = if room > 0. { room * libm::tanhf(d / room) } else { 0. };
    Target { v: -(s_set + up) * (1 << 5) as f32, gains: e.gains }
}

/// The weight of an estimate: the counts' (`Q_MID`) and the infrared's (`IR_MID`), multiplied. Returns (the weight, the counts', the infrared's).
fn weight(quanta: &[f32; 4], ir: f32) -> (f32, f32, f32) {
    let counts: f32 = quanta.iter().map(|&q| 0.5 * (1. + libm::tanhf((q - Q_MID) * (1. / Q_SCALE)))).product();
    let irw = 1. / (1. + libm::expf((ir - IR_MID) * IR_SLOPE));
    (counts * irw, counts, irw)
}

/// The panel's own light at the sensor now, by channel (clear, red, green, blue), in counts at gain 8: for each kept square of `LEAK`, the mean light of each primary over the square as the panel shows it (the 8-bit codes of the phase on the layer, (c/255)^γ), times the square's leak, by the primary's channel shares, scaled by the panel's native peak over the one the grid was read at. Zero with the screen off.
fn leak(lights: &[f32; 256], width: usize, height: usize) -> [f32; 4] {
    if ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1 {
        return [0.; 4];
    }
    let words = crate::shown_words(width, height);
    let half = LEAK_PITCH / 2;
    let mut acc = [0f32; 3];
    for j in 0..16 {
        for i in 0..16 {
            if LEAK[0][j][i] | LEAK[1][j][i] | LEAK[2][j][i] == 0 {
                continue;
            }
            // The square on this glass, by its share of the measured one (the same glass on the Pro, where this thread alone runs). No bounds test: every kept square lies 346 to 493 px across and 115 to 262 px down the measured glass, well inside it, and a glass of another size scales them inside it.
            let cx = (LEAK_X0 + LEAK_PITCH * i) * width / LEAK_GLASS.0;
            let cy = (LEAK_Y0 + LEAK_PITCH * j) * height / LEAK_GLASS.1;
            let mut sum = [0f32; 3];
            for y in cy - half..=cy + half {
                for &w in &words[y * width + cx - half..=y * width + cx + half] {
                    sum[0] += lights[(w >> 4 & 0xFF) as usize];
                    sum[1] += lights[(w >> 14 & 0xFF) as usize];
                    sum[2] += lights[(w >> 24 & 0xFF) as usize];
                }
            }
            let n = ((2 * half + 1) * (2 * half + 1)) as f32;
            for p in 0..3 {
                acc[p] += LEAK[p][j][i] as f32 * sum[p] / n;
            }
        }
    }
    let scale = LEAK_TO_G8 * f32::from_bits(PANEL_NITS.load(Ordering::Acquire)) / LEAK_NITS;
    core::array::from_fn(|c| (0..3).map(|p| acc[p] * LEAK_CH[p][c] as f32 / LEAK_SUM[p] as f32).sum::<f32>() * scale)
}

/// A console line in a buffer of its own: this thread never allocates (the display's heap is the render thread's bump, reset each pass).
struct Line {
    buf: [u8; 256],
    n: usize,
}
impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.n < self.buf.len() {
                self.buf[self.n] = b;
                self.n += 1;
            }
        }
        Ok(())
    }
}

/// The estimate's thread (main.rs spawns it on husky, where the leak and the matrix were measured): asleep on the light mailbox's sequence word, a push wake at each publish; on each new raw sample while the white preference is not absolute, the estimate made and published, the render thread's bell rung when its target moved at all (the present takes every change, present.rs), and at most one console line a second.
pub extern "C" fn thread(grants: u64) -> ! {
    let say = |t: &[u8]| ferros_sys::console(grants, t);
    let mut token = [0u8; 32];
    let Some(r) = Reader::open(LIGHT, 0, &mut token) else {
        say(b"display: ambient: no light mailbox (a kernel from before 2026-12-03, or refused): the white preference stays absolute\n");
        loop {
            ferros_sys::sleep_until(u64::MAX);
        }
    };
    let (width, height) = unsafe { crate::SCREEN_WH };
    let (width, height) = (width as usize, height as usize);
    let gm = crate::panel_gamma();
    let lights: [f32; 256] = core::array::from_fn(|c| crate::odt::pow(c as f32 * (1. / 255.), gm));
    let mut words = [0u64; light::WORDS];
    let mut seq = r.seq();
    let (mut last, mut said_at, mut rung) = (0u32, 0u64, Target { v: -1., gains: [1.; 3] });
    loop {
        seq = r.wait(seq, 0);
        let mode = ferros_sys::pref(ferros_sys::PREF_WHITE);
        if mode == ferros_sys::WHITE_ABSOLUTE {
            continue;
        }
        let Got::Fresh { kind: light::KIND, .. } = r.read(&mut words) else { continue };
        let Some(blocks) = light::decode(&words) else { continue };
        let raw = &blocks[light::RAW];
        // WHY the test: a sample shorter than the report's twelve floats (the gain word at 7, the IR ratio at 11) is not the report this was measured on.
        if raw.samples == last || raw.floats < 12 {
            continue;
        }
        last = raw.samples;
        let t0 = ferros_sys::now();
        let f = &raw.raw;
        // The gain word: the four channels' gains as decimal digit pairs (clear, red, green, blue), the AoC's packing; exact in an f32 (under 2^24).
        let word = f[7] as u32;
        let g = [word / 1_000_000 % 100, word / 10_000 % 100, word / 100 % 100, word % 100].map(|g| g as f32);
        let at8: [f32; 4] = core::array::from_fn(|c| f[1 + c] * libm::exp2f(8. - g[c]));
        let lk = leak(&lights, width, height);
        let amb: [f32; 4] = core::array::from_fn(|c| at8[c] - lk[c]);
        let rgb: [f32; 3] = core::array::from_fn(|r| (0..4).map(|c| TO_VSF[r][c] * amb[c]).sum());
        use vsf::colour::{LMS2PHOTOPIC, VSF_RGB2LMS};
        let lms: [f32; 3] = core::array::from_fn(|k| (0..3).map(|c| VSF_RGB2LMS[c * 3 + k] * rgb[c]).sum());
        // E's cones are each 1 (VSF_RGB2LMS's columns sum to 1 by cone), so its luminance is the weights' sum.
        let y = (0..3).map(|k| LMS2PHOTOPIC[k] * lms[k]).sum::<f32>();
        let y_e: f32 = LMS2PHOTOPIC.iter().sum();
        let lux_matrix = LUX_PER_E * y / y_e;
        // The illuminance paper's white follows: the AoC's own lux (raw float 0), which reads in the dark, less the panel's own light by its share of the clear channel, f0 · (1 − c · leak / (c² + 1)), c the clear count at gain 8: f0 · ambient / clear where the count is well above one, f0 itself where it is near none (a dark screen in a dark room), C∞ between (the reciprocal softened by a count).
        let lux = f[0] * (1. - at8[0] * lk[0] / (at8[0] * at8[0] + 1.));
        let quanta: [f32; 4] = core::array::from_fn(|c| amb[c] * libm::exp2f(g[c] - 8.) * 4.);
        let (w, wc, wi) = weight(&quanta, f[11]);
        // The room's white over E's, cone by cone, at E's luminance; WHY the smooth positive parts: a cone or the luminance of an estimate the leak overshot is under 0, which no adaptation means, and where the weight is near 0 anyway; (x + √(x² + ε²)) / 2 keeps every ratio finite (ε 2^-24 W/m² per nm, under a hundredth of a lux) with no kink.
        let pos = |x: f32| (x + libm::sqrtf(x * x + (1. / (1u32 << 24) as f32) * (1. / (1u32 << 24) as f32))) * 0.5;
        let gains: [f32; 3] = core::array::from_fn(|k| 1. + w * (pos(lms[k]) / pos(y / y_e) - 1.));
        let e = Est { gains, lux, weight: w };
        publish(&e);
        let b = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
        let t = target(mode, b);
        if t != rung {
            rung = t;
            crate::ring_bell();
        }
        if said_at == 0 || ferros_sys::us_since(said_at) >= SAY_US {
            said_at = ferros_sys::now().max(1);
            let sum = rgb[0] + rgb[1] + rgb[2];
            let mut l = Line { buf: [0; 256], n: 0 };
            let _ = core::fmt::write(
                &mut l,
                format_args!(
                    "display: ambient {} A#{}: r {:.4} g {:.4} lux {:.2} (aoc {:.2}, matrix {:.1}) weight {:.3} (counts {:.3}, ir {:.3}) ir ratio {:.3} wide/clear {:.2} leak clear {:.2} of {:.2} gains {:.3} {:.3} {:.3} white {:.1} cd/m2 in A#{} us\n",
                    if mode == ferros_sys::WHITE_PAPER { "paper" } else { "colour" },
                    raw.samples,
                    rgb[0] / sum,
                    rgb[1] / sum,
                    lux,
                    f[0],
                    lux_matrix,
                    w,
                    wc,
                    wi,
                    f[11],
                    f[6] / f[1],
                    lk[0],
                    at8[0],
                    gains[0],
                    gains[1],
                    gains[2],
                    crate::brightness_f(t.v).0,
                    ferros_sys::us_since(t0),
                ),
            );
            say(&l.buf[..l.n]);
        }
    }
}
