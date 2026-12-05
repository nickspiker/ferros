//! The room's light and the display's white (owner, 2026-12-04: "add two options under appearance in addition to the current absolute ODT"; SETTINGS.md "The display's white", COMPOSITOR.md "The room's white").
//!
//! Preference 11 (`PREF_WHITE`) picks one of three: absolute (E at the set stop, as always), colour (the UI's working values taken as reflectances and multiplied, channel by channel, by the room's illuminant in VSF RGB, its white at the slider's stop), or relative (the same multiply, the white at the room's illuminance over π at the panel's full code, no headroom, the slider set aside: a sheet of paper in the room's light). Owner, 2026-12-04: "It's simple math. We calculate the colour in VSF RGB of the illuminant in the scene and multiply." No cone space, no von Kries, nothing compensating for the eye.
//!
//! The estimate, on a thread of its own (`thread`), asleep on the light mailbox's sequence word (a push wake at each publish, never a timer): on each new raw sample of the TMD3719 under the glass (the AoC's report, USF type 54; docs/SENSORS.md "The light mailbox"), each channel to gain 8 by its gain, the panel's own light at the sensor taken off (`leak`: the measured leak kernel times what the panel shows in that square centimetre now, at its brightness), then the measured 3 by 4 matrix to VSF RGB (`TO_VSF`), the illuminant's colour, its chromaticity tapered toward E by a weight on the counts (`weight`) in a dark room.
//! The multiply, in the render thread's pass (main.rs `present_take`, where the brightness preference sets the present): the illuminant and the white from `target`, every change taken (present.rs: the present stage's matrix and roll-off, no bake and no app told), applied from the next composed frame; nothing animated, no ramp, no timer, no gate.
//! A window that declares its colour absolute (ferros_sys `window::ABSOLUTE`) keeps E at the set stop (present.rs, the absolute set): the camera's preview, a picture, a video.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use ferros_sys::mailbox::{light, Got, Reader, LIGHT};

/// The 3 by 4 matrix from the raw report's clear, red, green and blue (raw floats 1 to 4, each at gain 8: the count times 2^(8 - g)) to VSF RGB (W/m² per nm thru VSF's Stockman and Sharpe 10° observer), rows R, G, B.
/// Measured 2026-12-04 against the Sekonic C-7000 (keys/husky/cal-2026-12-04/matrix-aoc-report-to-vsf-rgb.txt; docs/SENSORS.md "Illuminants against the Sekonic C-7000"), the least squares over every illuminant captured, each row weighted to unit luminance (2026-12-05, the owner: "a best fit solve for everything I captured"): an RGB panel's red, green and blue, its fake tungsten (2773 K) and fake daylight (7197 K) at full and the daylight at 390, 9069, 2385 and 743 lux, and a filament at 2163, 2165, 2081, 1970, 1809 and 1763 K.
/// Held out one at a time, every white comes back within 0.07 of chromaticity (r, g), the LEDs about 0.04 greener than the meter and the filament within 0.05 in r down to 1970 K; the fit on the LED rows alone (until 2026-12-05) put those within 0.003 and the filament 0.1 to 0.2 off with its luminance 1.6 to 2.5 times the meter's.
/// The knife edge no fit removes: blue's photodiode leaks infrared and the only infrared term the report offers is clear minus red minus green (the wide channel clips near 74 raw and the IR slot reads 0), so a 10 percent error on clear moves r by 0.17; the per-channel gain steps are the registry's (`GAIN_SHARE`). Model tier, one unit; a per-unit matrix from the vault later.
const TO_VSF: [[f32; 4]; 3] = [
    [5.9765962e-04, -3.0958663e-04, -3.9553582e-04, -6.1022332e-04],
    [4.1170321e-04, -4.1679643e-04, 5.0609090e-04, -4.9908212e-04],
    [1.0470028e-03, -1.0356158e-03, -1.6642336e-03, 1.1676672e-03],
];

/// The sensor's gain steps by channel (clear, red, green, blue), each gain's count as a share of gain 8's for the same light, from this unit's AoC registry (keys/husky/vault-export-2026-11-24/aoc.reg.3, `<channel>_gain<n>_ratio`, Google's own per-unit calibration; found 2026-12-05 after a night of trying to measure them from the report, SENSORS.md "The ladder's first runs"): gain 6 to 11, gain 8 one by definition; below gain 6 the nominal doubling from gain 6's measured share.
/// The steps are near the nominal doubling but not it (gain 10 reads 4.17 times gain 8, gain 11 8.9 times), and the four channels agree within a percent; `TO_VSF` was fitted with these.
/// A read of the registry at run time, for a unit whose numbers differ, belongs to the sensors process (it holds the registry text for its overrides) and the light mailbox: later.
const GAIN_SHARE: [[f32; 6]; 4] = [
    [4.03185775961208, 2.01192204106987, 1., 0.493194253562113, 0.239671782885746, 0.112454043815857],
    [4.04075479687336, 2.0144040858996, 1., 0.49237577488601, 0.238467073442303, 0.111048021355829],
    [4.0429883978271, 2.01530710821323, 1., 0.491816334907285, 0.237599908234773, 0.110130416835213],
    [4.03971141006614, 2.0141120183188, 1., 0.492338627586782, 0.238519151575129, 0.111121334215689],
];
/// A channel's count at gain `g` to gain 8: times its share (`GAIN_SHARE`, gains 6 to 11), or below gain 6 the nominal doubling from gain 6.
fn to_gain8(c: usize, g: f32) -> f32 {
    let g = g as usize;
    if g >= 6 && g <= 11 {
        GAIN_SHARE[c][g - 6]
    } else {
        GAIN_SHARE[c][0] * libm::exp2f(6. - g as f32)
    }
}

/// The integration time `TO_VSF` and the leak were measured at, in microseconds (raw float 8 then): counts at another are scaled to it.
const ITIME_REF: f32 = 200000.;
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
/// The AoC's IR ratio, raw float 11 counted from 0, logged and not used (its lean toward E went 2026-12-04, the owner: IR "not a big deal"): measured 2026-12-04 at 4.5 to 4.9 under the filament, 1.3 to 1.5 under the fake tungsten LED, under 0.5 under every LED daylight; the wide over clear ratio (2.1 to 6 under the filament, 0.44 to 0.56 under every LED) is logged beside it.
/// The illuminance's softness at zero, in lux (`target`): a lux of 0 (a dark room) reads as 2^-5 lux (half the softness), a white of 0.01 cd/m², under the panel's lowest code at every brightness, and never 0 itself (the roll-off's gain is atanh of the white's share, which a white of 0 makes 0).
const LUX_SOFT: f32 = 1. / (1 << 4) as f32;
/// At most one console line in this many microseconds (2^20, about a second): the estimate for the Log page.
const SAY_US: u64 = 1 << 20;

/// The newest estimate, as f32 bits: the illuminant's VSF RGB at unit luminance, its chromaticity already blended toward E's by the weight, the illuminance in lux (the AoC's, less the panel's own light; never weighted), the weight. Written by `thread` alone, under `EST_SEQ` (odd while it writes).
static EST: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
static EST_SEQ: AtomicU64 = AtomicU64::new(0);
/// The white in force, in 32nds of a stop below the brightest (f32 bits; `Target::v`), set by the render thread with each change: display op 92, which the map reads when the person leaves relative, so the slider takes the white relative left (owner, 2026-12-04: no step leaving it).
pub static WHITE_V: AtomicU32 = AtomicU32::new(0);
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

/// What the present is set for: the white in 32nds of a stop below the brightest (main.rs `brightness_f`) and the illuminant's VSF RGB at unit luminance (`gains`).
#[derive(Clone, Copy, PartialEq)]
pub struct Target {
    pub v: f32,
    pub gains: [f32; 3],
}

impl Target {
    /// The room's light on the UI (owner, 2026-12-04: "It's simple math. We calculate the colour in VSF RGB of the illuminant in the scene and multiply."): the working values are reflectances (white 1, 1, 1), and each channel is multiplied by the illuminant's own VSF RGB at unit luminance (`gains`), nothing else: a diagonal, rows by columns. The identity at E.
    pub fn adapt(&self) -> [[f32; 3]; 3] {
        core::array::from_fn(|i| core::array::from_fn(|j| if i == j { self.gains[i] } else { 0. }))
    }
}

/// The present's target for white preference `mode` and brightness `b` (preference 3) under the newest estimate:
/// - absolute (0): the set stop, no adaptation;
/// - colour (1): the set stop and the illuminant at unit luminance, so the product's white has the stop's luminance;
/// - relative (2): the illuminant, and the white at the room's illuminance over π (500 lux about 160 cd/m²) from the AoC's lux, whatever the slider says (owner, 2026-12-04: "When set to relative, the brightness slider should def grey out"; the preference is kept, so leaving relative brings it back), at the panel's full code with no headroom (owner: "Should be no highlight headroom either"); the level is not weighted, only the colour tapers to E.
pub fn target(mode: u8, b: u8) -> Target {
    if mode == ferros_sys::WHITE_ABSOLUTE {
        return Target { v: b as f32, gains: [1.; 3] };
    }
    let e = est();
    // Relative before any sample has landed (the display just started): the slider's white, the white in force the instant before, until the first sample moves it (owner, 2026-12-04: no near-black pass at the switch).
    if mode != ferros_sys::WHITE_PAPER || EST_SEQ.load(Ordering::Acquire) == 0 {
        return Target { v: b as f32, gains: e.gains };
    }
    let top = crate::brightness_f(0.).0;
    // WHY the smooth positive part: the lux less the panel's own light can be under 0 (the leak's model over the AoC's), which has no logarithm; (x + √(x² + h²)) / 2 is the lux where it is well above `LUX_SOFT` and goes toward 0 smoothly under it, never reaching it.
    let lux = (e.lux + libm::sqrtf(e.lux * e.lux + LUX_SOFT * LUX_SOFT)) * 0.5;
    let s_paper = libm::log2f(lux * (1. / core::f32::consts::PI) / top);
    // The room's white straight, in the stops' encoding (`brightness_f`: 32nds of a stop under the brightest slider white, under 0 for a room brighter than it): no cap and no headroom here, the panel's setting and the light's scale follow from it (main.rs `present_take`).
    Target { v: -s_paper * (1 << 5) as f32, gains: e.gains }
}

/// The weight of an estimate's colour: the counts' (`Q_MID`), each channel's multiplied, the dark-room taper toward E the owner asked for; nothing else leans on it (the IR lean went 2026-12-04, the owner: IR "not a big deal", and a lean is a compensation he did not ask for).
fn weight(quanta: &[f32; 4]) -> f32 {
    quanta.iter().map(|&q| 0.5 * (1. + libm::tanhf((q - Q_MID) * (1. / Q_SCALE)))).product()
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
    buf: [u8; 1 << 9],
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
        // The estimate is made in every mode, absolute too (owner, 2026-12-04: a switch into relative must not flash near black or wait for the next sample): the newest sample's lux and gains are in force the instant the mode changes. About 3 ms a sample, two samples a second.
        let mode = ferros_sys::pref(ferros_sys::PREF_WHITE);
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
        // WHY the test: the integration time (raw float 8, microseconds) is the AoC's word, and a report without one has no rate to read its counts by.
        if f[8] <= 0. {
            continue;
        }
        // Each count to gain 8 by the registry's measured share of its gain (`to_gain8`, the nominal doubling until 2026-12-05) and to the matrix's 200 ms (the AoC integrates 1.6 s at a low DBV since the sensors process tells it the panel's, 2026-12-04): times the share and 200000 / itime.
        let rate = ITIME_REF / f[8];
        let at8: [f32; 4] = core::array::from_fn(|c| f[1 + c] * to_gain8(c, g[c]) * rate);
        let lk = leak(&lights, width, height);
        let amb: [f32; 4] = core::array::from_fn(|c| at8[c] - lk[c]);
        let rgb: [f32; 3] = core::array::from_fn(|r| (0..4).map(|c| TO_VSF[r][c] * amb[c]).sum());
        // The illuminant's VSF luminance (vsf's photopic weights, E's 1, 1, 1 at 1).
        let y = vsf::colour::convert::vsf_rgb_to_photopic_f32(rgb[0], rgb[1], rgb[2]);
        let lux_matrix = LUX_PER_E * y;
        // The illuminance the relative white follows: the AoC's own lux (raw float 0), which reads in the dark, less the panel's own light by its share of the clear channel, f0 · (1 − c · leak / (c² + 1)), c the clear count at gain 8: f0 · ambient / clear where the count is well above one, f0 itself where it is near none (a dark screen in a dark room), C∞ between (the reciprocal softened by a count).
        let lux = f[0] * (1. - at8[0] * lk[0] / (at8[0] * at8[0] + 1.));
        let quanta: [f32; 4] = core::array::from_fn(|c| amb[c] / to_gain8(c, g[c]) * 4. / rate);
        let w = weight(&quanta);
        // The illuminant's VSF RGB at unit luminance (its colour, the display's own space), its chromaticity blended toward E's (1, 1, 1) by the counts' weight: a blend of two unit-luminance triples keeps unit luminance. WHY the smooth positive part: the luminance of an estimate the leak overshot is under 0, where the weight is near 0 anyway; (x + √(x² + ε²)) / 2 keeps the ratio finite (ε 2^-24 W/m² per nm, under a hundredth of a lux) with no kink.
        let pos = |x: f32| (x + libm::sqrtf(x * x + (1. / (1u32 << 24) as f32) * (1. / (1u32 << 24) as f32))) * 0.5;
        let gains: [f32; 3] = core::array::from_fn(|k| 1. + w * (rgb[k] / pos(y) - 1.));
        let e = Est { gains, lux, weight: w };
        publish(&e);
        let b = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
        let t = target(mode, b);
        if t != rung {
            rung = t;
            crate::ring_bell();
        }
        if mode != ferros_sys::WHITE_ABSOLUTE && (said_at == 0 || ferros_sys::us_since(said_at) >= SAY_US) {
            said_at = ferros_sys::now().max(1);
            let sum = rgb[0] + rgb[1] + rgb[2];
            let mut l = Line { buf: [0; 1 << 9], n: 0 };
            let _ = core::fmt::write(
                &mut l,
                format_args!(
                    "display: ambient {} A#{}: r {:.4} g {:.4} lux {:.2} (aoc {:.2}, matrix {:.1}) gains A#{} itime A#{} weight {:.3} ir ratio {:.3} wide/clear {:.2} leak clear {:.2} of {:.2} illuminant {:.3} {:.3} {:.3} white {:.1} cd/m2 in A#{} us\n",
                    if mode == ferros_sys::WHITE_PAPER { "paper" } else { "ambient" },
                    raw.samples,
                    rgb[0] / sum,
                    rgb[1] / sum,
                    lux,
                    f[0],
                    lux_matrix,
                    word,
                    f[8] as u32,
                    w,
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
