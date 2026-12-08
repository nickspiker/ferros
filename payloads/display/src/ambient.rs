//! The room's light and the display's white (owner, 2026-12-04: "add two options under appearance in addition to the current absolute ODT"; SETTINGS.md "The display's white", COMPOSITOR.md "The room's white").
//!
//! Preference 11 (`PREF_WHITE`) picks one of three: absolute (E at the set stop, as always), colour (the UI's working values taken as reflectances and multiplied, channel by channel, by the room's illuminant in VSF RGB, its white at the slider's stop), or relative (the same multiply, the white at the room's illuminance over π at the panel's full code, no headroom, the slider set aside: a sheet of paper in the room's light). Owner, 2026-12-04: "It's simple math. We calculate the colour in VSF RGB of the illuminant in the scene and multiply." No cone space, no von Kries, nothing compensating for the eye.
//!
//! The estimate, on a thread of its own (`thread`), asleep on the light mailbox's sequence word (a push wake at each publish, never a timer): at each new frame of the TMD3719 under the glass the five channels' levels move (room.rs: a running estimate that takes a switched light at that read and averages a still room over thousands, with no sum to wait for; owner, 2026-12-07: "I turn off the light, wait 1/10th of a second. no change"), and from those levels the estimate is made (ferros's own driver's block since 2026-12-05, ferros_sys::mailbox::light `Chip`; docs/SENSORS.md "ferros drives the TMD3719"; the AoC's report, USF type 54, until Google's driver went), each channel to gain 8 by its gain code, the panel's own light at the sensor taken off (`leak`: the measured leak kernel times what the panel shows in that square centimetre now, at its brightness), then the fitted pieces to VSF RGB (`TO_VSF` for LEDs and the sky, `fil_rg` and `FIL_SUM` for a filament, blended by wideband over clear), the illuminant's colour, its chromaticity tapered toward E by a weight on the counts (`weight`) in a dark room.
//! The multiply, in the render thread's pass (main.rs `present_take`, where the brightness preference sets the present): the illuminant and the white from `target`, every change taken (present.rs: the present stage's matrix and roll-off, no bake and no app told), applied from the next composed frame; nothing animated, no ramp, no timer, no gate.
//! A window that declares its colour absolute (ferros_sys `window::ABSOLUTE`) keeps E at the set stop (present.rs, the absolute set): the camera's preview, a picture, a video.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use ferros_sys::mailbox::{light, Got, Reader, LIGHT};

// The channels' running levels (its own file so tools/room-check runs it on the host).
#[path = "room.rs"]
mod room;

/// The room's light from the chip's own counts (2026-12-05 evening, the coordinator's fit of the owner's calibration: the chip's dark-window captures against the Sekonic C-7000 thru VSF's Stockman and Sharpe 10° observer; keys/husky/cal-2026-12-05/illuminants.txt and sekonic/, the pairs and the fit in the coordinator's scratch, pairs.txt and cal5-fit.py). Units: the dark window's sums per integration, each channel to gain code 8 (`to_gain8`, wideband by clear's column as Cal takes it), at the window the fit was read with (`ITIME_REF`), the panel's leak off (`DIP_SHARE`).
/// Two pieces, blended by wideband over clear (`blend`):
/// - the LEDs and the sky (`TO_VSF`): a 3 by 5 over clear, red, green, blue and wideband to VSF RGB, rows R, G, B; held out one at a time, mean 0.010 and worst 0.037 in chromaticity over the overcast sky, the fake daylight and the fake tungsten at three levels each, both passes; the sky exact;
/// - the filament (`fil_rg`, `FIL_SUM`): its chromaticity as a quadratic in wideband over clear thru the three temperatures captured (2170, 1919, 1678 K at 3.40, 4.34, 6.18): exact at those three, nothing held out; its luminance a share of clear.
/// Model tier, one unit; a per-unit fit from the vault later.
const TO_VSF: [[f32; 5]; 3] = [
    [2.823e-4, -1.482e-4, -6.953e-4, 3.926e-4, -4.7e-6],
    [2.376e-4, -1.871e-4, -5.069e-4, 4.112e-4, 1.41e-5],
    [1.691e-4, -2.036e-4, -5.34e-4, 8.127e-4, 3.26e-5],
];
/// The filament's chromaticity (r, g) at wideband over clear `w` (see `TO_VSF`).
fn fil_rg(w: f32) -> (f32, f32) {
    (-0.00447 * w * w + 0.07743 * w + 0.38947, -0.00028 * w * w - 0.01401 * w + 0.39177)
}
/// The filament's VSF RGB sum (R + G + B, the fit's luminance unit) per clear count at code 8 an integration: 7.15e-5 and 6.99e-5 at the two brighter levels, the dimmest (at 10 counts) 28 percent lower; its photopic luminance follows from its colour (about 2.7e-5 a count at 2170 K).
const FIL_SUM: f32 = 7e-5;
/// The blend's centre and width in wideband over clear: ½(1 + tanh((w − 2) / ½)), 0.002 at the LEDs' 0.5, 0.04 at the sky's 1.2, 0.996 at the bulb's 3.4; C∞, no clamp.
const BLEND_MID: f32 = 2.;
const BLEND_SCALE: f32 = 0.5;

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

/// The chip's oscillator period in nanoseconds (2.7127 µs; ferros_sys::mailbox::light `Chip`): an integration is (ATIME + 1) · (ASTEP + 1) of them.
const OSC_NS: f32 = 2712.7;
/// The window `TO_VSF` and the filament were fitted at, in nanoseconds as the block's ATIME and ASTEP give it: ATIME 0, ASTEP 54, 55 cycles, 149 µs (the sensors' dark window, c0a99edd); counts in another window are scaled to it.
const ITIME_REF: f32 = 55. * OSC_NS;
/// The console line's step: a line when the room's white as published stands a 32nd of a stop from the last line's, or an illuminant gain 2^-7 from it. What is sent to the present is decided by the panel's own codes (room.rs `code_moved`), not by these.
/// Until 2026-12-07 these gated the present itself, with a sum of 2^7 integrations an estimate (`SUM_INTEGRATIONS`, 5.6 s at the dark window's 23 integrations a second and begun again at every gain code step), against a present 27 times a second at rest from single frames' shot noise (2026-12-05); room.rs replaces both.
const STEP_V: f32 = 1.;
const STEP_GAIN: f32 = 1. / (1 << 7) as f32;
/// The integrations the counts' weight (`weight`) takes a level to stand on, at most: 2^7, the sum the weight's `Q_MID` was set against; the level's own count of them (room.rs `Took::thin`) where it is fewer, joined as 1 / (1/n + 2^-7), smooth.
const WEIGHT_INTEGRATIONS: f32 = (1 << 7) as f32;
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
/// The window the grid was read with: Google's 1.6 ms integration at SYNC_DELAY 124 (338 µs after VSYNC), on the panel's lit plateau, in nanoseconds (the AoC report's raw float 8 at HBM).
const LEAK_ITIME: f32 = 1_600_000.;
/// The panel's light at the sensor in the chip block's window as a share of the plateau's (2026-12-05, the sensors agent, commit c0a99edd, SENSORS.md "ferros drives the TMD3719"): the window integrates 149 µs from 135 oscillator cycles after TE2's rise (ASTEP 54), inside the panel's dark slot now that TE2 is fixed (DISPLAY-CALIB.md "Emission duty" section 5), where a white panel at the top code adds about 2 percent of its lit level (12 to 14 clear counts an integration at gain code 8 against black's 8.5 to 9.3, lit about 220). 1/64 (1.6 percent) is the nearest power of two to the 2 percent measured. Until then 3/8, the 382 µs window at 3852 µs in the wandering slot.
/// It holds for that window only: a sensors process that moves the window (the block carries its SYNC_DELAY, said on the console at each change, `thread`) makes it wrong until it is measured again there.
const DIP_SHARE: f32 = 1. / (1 << 6) as f32;
/// The sync delay `DIP_SHARE` was measured at, in oscillator cycles.
const DIP_DELAY: u16 = 135;

/// The counts' weight (`weight`): a channel's quanta (quarter counts at its own gain, after the leak) through ½(1 + tanh((q − `Q_MID`) / `Q_SCALE`)), each channel's weight multiplied. C∞, no clamp: 0.5 at 16 quanta (4 counts, a quantisation step of 6 percent), 0.98 at 32, 0.02 at 0 and nothing below. The product makes the weakest channel rule (blue, in a warm dim room).
const Q_MID: f32 = (1 << 4) as f32;
const Q_SCALE: f32 = (1 << 3) as f32;
/// The AoC's IR ratio, raw float 11 counted from 0, logged and not used (its lean toward E went 2026-12-04, the owner: IR "not a big deal"): measured 2026-12-04 at 4.5 to 4.9 under the filament, 1.3 to 1.5 under the fake tungsten LED, under 0.5 under every LED daylight; the wide over clear ratio (2.1 to 6 under the filament, 0.44 to 0.56 under every LED) is logged beside it.
/// The illuminance's softness at zero, in lux (`target`): a lux of 0 (a dark room) reads as 2^-5 lux (half the softness), a white of 0.01 cd/m², under the panel's lowest code at every brightness, and never 0 itself (the roll-off's gain is atanh of the white's share, which a white of 0 makes 0).
const LUX_SOFT: f32 = 1. / (1 << 4) as f32;
/// The newest estimate, as f32 bits: the illuminant's VSF RGB at unit luminance, its chromaticity already blended toward E's by the weight, the illuminance in lux (the AoC's, less the panel's own light; never weighted), the weight. Written by `thread` alone, under `EST_SEQ` (odd while it writes).
static EST: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
static EST_SEQ: AtomicU64 = AtomicU64::new(0);
/// The white in force, in 32nds of a stop below the brightest (f32 bits; `Target::v`), set by the render thread with each change: display op 92, which the map reads when the person leaves relative, so the slider takes the white relative left (owner, 2026-12-04: no step leaving it).
pub static WHITE_V: AtomicU32 = AtomicU32::new(0);
/// The panel's native peak now (cd/m², f32 bits), set by the render thread with each present: the leak's scale.
pub static PANEL_NITS: AtomicU32 = AtomicU32::new(0);

/// The thread's own account for the kept log (2026-12-07, the owner's Pro on release Ter: "When I set it to paper it initially changes to something ... when I move around, nothing happens. Dark room, no change. Should be black, it's not", with nothing in the device's log to say whether the estimate stopped, read the panel's own light or was never applied): written by `thread` alone, read by the render thread for its line at each change of the white preference (main.rs `white_line`).
/// The counter (ferros_sys::now) at the newest chip frame taken and at the newest estimate made, zero until the first.
pub static SEEN_AT: AtomicU64 = AtomicU64::new(0);
pub static MADE_AT: AtomicU64 = AtomicU64::new(0);
/// The chip's integrations as the newest frame taken counted them, the estimates made (one a frame since 2026-12-07), and those sent to the present (the white moved by a code of the panel's, room.rs `code_moved`).
/// `BEGUN_AGAIN` counted the sums a gain code step began again; there is no sum now and it stays 0, kept for main.rs `white_line`, which still prints it.
pub static SEEN_TOTAL: AtomicU32 = AtomicU32::new(0);
pub static MADE: AtomicU32 = AtomicU32::new(0);
pub static MOVED: AtomicU32 = AtomicU32::new(0);
pub static BEGUN_AGAIN: AtomicU32 = AtomicU32::new(0);
/// A kept line when the paper white stands this far from the last kept line's (2^5 thirty-seconds of a stop: one stop), or an illuminant gain by `KEEP_GAIN` (a quarter): a room that changed, not its noise, so a session keeps a handful (each is a flash write under the kernel lock).
const KEEP_V: f32 = (1 << 5) as f32;
const KEEP_GAIN: f32 = 1. / (1 << 2) as f32;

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
/// - relative (2): the illuminant, and the white at the room's illuminance over π (500 lux about 160 cd/m²) from the matrix's lux (the AoC's own lux until 2026-12-05), whatever the slider says (owner, 2026-12-04: "When set to relative, the brightness slider should def grey out"; the preference is kept, so leaving relative brings it back), at the panel's full code with no headroom (owner: "Should be no highlight headroom either"); the level is not weighted, only the colour tapers to E.
pub fn target(mode: u8, b: u8) -> Target {
    if mode == ferros_sys::WHITE_ABSOLUTE {
        return Target { v: b as f32, gains: [1.; 3] };
    }
    let e = est();
    // Relative before any sample has landed (the display just started): the slider's white, the white in force the instant before, until the first sample moves it (owner, 2026-12-04: no near-black pass at the switch).
    if mode != ferros_sys::WHITE_PAPER || EST_SEQ.load(Ordering::Acquire) == 0 {
        return Target { v: b as f32, gains: e.gains };
    }
    Target { v: paper_v(e.lux), gains: e.gains }
}

/// The paper white for an illuminance, in the stops' encoding (`brightness_f`: 32nds of a stop under the brightest slider white, under 0 for a room brighter than it): the room's illuminance over π straight, no cap and no headroom here, the panel's setting and the light's scale follow from it (main.rs `present_take`).
fn paper_v(lux: f32) -> f32 {
    let top = crate::brightness_f(0.).0;
    // WHY the smooth positive part: the lux less the panel's own light can be under 0 (the leak's model over the counts), which has no logarithm; (x + √(x² + h²)) / 2 is the lux where it is well above `LUX_SOFT` and goes toward 0 smoothly under it, never reaching it.
    let lux = (lux + libm::sqrtf(lux * lux + LUX_SOFT * LUX_SOFT)) * 0.5;
    -libm::log2f(lux * (1. / core::f32::consts::PI) / top) * (1 << 5) as f32
}

/// The weight of an estimate's colour: the counts' (`Q_MID`), each channel's multiplied, the dark-room taper toward E the owner asked for; nothing else leans on it (the IR lean went 2026-12-04, the owner: IR "not a big deal", and a lean is a compensation he did not ask for).
fn weight(quanta: &[f32; 4]) -> f32 {
    quanta.iter().map(|&q| 0.5 * (1. + libm::tanhf((q - Q_MID) * (1. / Q_SCALE)))).product()
}

/// The panel's own light at the sensor now, by channel (clear, red, green, blue), in counts at gain 8: for each kept square of `LEAK`, the mean light of each primary over the square as the panel shows it (the 8-bit codes of the phase on the layer, (c/255)^γ), times the square's leak, by the primary's channel shares, scaled by the panel's native peak over the one the grid was read at. Zero with the screen off.
/// With it, what the panel shows over the sensor: each primary's light as a share of its full code, the squares weighed by their leak (for the kept line: a leak of nothing under a dark deck is told from one under a white page).
fn leak(lights: &[f32; 256], width: usize, height: usize) -> ([f32; 4], [f32; 3]) {
    if ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1 {
        return ([0.; 4], [0.; 3]);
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
    (core::array::from_fn(|c| (0..3).map(|p| acc[p] * LEAK_CH[p][c] as f32 / LEAK_SUM[p] as f32).sum::<f32>() * scale), core::array::from_fn(|p| acc[p] / LEAK_SUM[p] as f32))
}

/// A console line in a buffer of its own: this thread never allocates (the display's heap is the render thread's bump, reset each pass).
struct Line<const N: usize = { 1 << 9 }> {
    buf: [u8; N],
    n: usize,
}
impl<const N: usize> core::fmt::Write for Line<N> {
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

/// The estimate's thread (main.rs spawns it on husky, where the leak and the matrix were measured): asleep on the light mailbox's sequence word, a push wake at each publish; on each new chip frame (a read of the FIFO, one or two integrations of the dark window, some 15 a second) the channels' levels move (room.rs) and the estimate is made from them; it is published and the render thread's bell rung only when the room's white moved by a code of the panel's (room.rs `code_moved`), and a console line said only when it moved by a visible step (`STEP_V`, `STEP_GAIN`) while the white preference is not absolute.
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
    // Room for the lit window's block and the pair's solution after the chip's, which only the kept line reads.
    let mut words = [0u64; light::PAIR_WORDS];
    let mut seq = r.seq();
    let mut last = 0u32;
    // The channels' levels (clear, red, green, blue and wideband: the chip's channels 0 to 3 and 5), per integration at gain code 8 in the fit's window (`ITIME_REF`).
    let mut levels = room::Room::new();
    // The white last sent to the present, by working channel (its luminance times each illuminant gain), and how often one was sent since the console's last line.
    let mut held: Option<[f32; 3]> = None;
    let mut moves = 0u32;
    // What the console's last line said (the mode, the paper white, the gains), None while the white is absolute.
    let mut said: Option<(u8, f32, [f32; 3])> = None;
    // The counter at the chip's read before this one (0: none yet): a change of the room this read shows began after it.
    let mut read_before = 0u64;
    // The chip window's sync delay last said (`DIP_SHARE` holds for one).
    let mut delay_said = u16::MAX;
    // What the last kept line said (the mode, the paper white, the gains, whether a gain was not a finite number), None while the white is absolute.
    let mut kept: Option<(u8, f32, [f32; 3], bool)> = None;
    loop {
        seq = r.wait(seq, 0);
        // The estimate is made in every mode, absolute too (owner, 2026-12-04: a switch into relative must not flash near black or wait for the next sample): the newest sample's lux and gains are in force the instant the mode changes.
        let mode = ferros_sys::pref(ferros_sys::PREF_WHITE);
        let Got::Fresh { kind: light::KIND, len, .. } = r.read(&mut words) else { continue };
        // WHY the test: a publish without the chip's block (a sensors process from before 2026-12-05, when the AoC's raw report fed this) has no counts for the estimate.
        if len < light::ALL_WORDS {
            continue;
        }
        let Some(chip) = light::chip(&words) else { continue };
        // WHY the test: a publish for another block's sample carries the same chip frame, and a frame of no integrations has no counts to divide.
        if chip.total == last || chip.frames == 0 {
            continue;
        }
        last = chip.total;
        let t0 = ferros_sys::now();
        SEEN_AT.store(t0, Ordering::Release);
        SEEN_TOTAL.store(chip.total, Ordering::Release);
        // ferros's own frame of the TMD3719 (docs/SENSORS.md "ferros drives the TMD3719"): each channel's counts summed over the read's integrations, to gain 8 by the registry's share of its gain code (`to_gain8`: code 8 the table's 1) and to the matrix's integration (`ITIME_REF`) from the window's, (ATIME + 1) · (ASTEP + 1) oscillator cycles.
        let itime = (chip.atime as f32 + 1.) * (chip.astep as f32 + 1.) * OSC_NS;
        let rate = ITIME_REF / itime;
        // Each channel (clear, red, green, blue, wideband) at its gain code (wideband by clear's share, as Cal takes it).
        let gcode = [chip.gains[0], chip.gains[1], chip.gains[2], chip.gains[3], chip.gains[5]];
        let share = |c: usize| to_gain8(if c == 4 { 0 } else { c }, gcode[c] as f32);
        // The levels take the read (room.rs): one count of a channel at its code is `unit` of the level's, so a gain code or a window that moved changes the read's noise and begins nothing again.
        let unit: [f32; 5] = core::array::from_fn(|c| share(c) * rate);
        let sums: [f32; 5] = core::array::from_fn(|c| chip.sums[[0usize, 1, 2, 3, 5][c]] as f32);
        let took = levels.take(&sums, chip.frames as f32, &gcode, &unit);
        // The levels per integration at gain code 8, in the fit's window (`at8`) and in the chip's own (`g8`).
        let at8 = levels.x;
        let g8: [f32; 5] = core::array::from_fn(|c| at8[c] / rate);
        // The panel's own light at the sensor in this window, in the same counts (gain 8, one integration): the grid's (`leak`, in the AoC report's quarter counts, so times four, read with a 1.6 ms window on the lit plateau) times the window's length over that one, times the dip's share (`DIP_SHARE`); none for wideband (the grid had no wideband column). Then taken off before the counts go to the fit's window.
        // The sensors' two-window solve (the pair lines' room) replaces this term once its dark window holds its codes in a dim room; not used yet.
        let (lk1, shown) = leak(&lights, width, height);
        let lk: [f32; 5] = core::array::from_fn(|c| if c < 4 { 4. * lk1[c] * (itime / LEAK_ITIME) * DIP_SHARE } else { 0. });
        let amb: [f32; 5] = core::array::from_fn(|c| (g8[c] - lk[c]) * rate);
        if chip.sync_delay != delay_said {
            delay_said = chip.sync_delay;
            let mut l = Line { buf: [0; 1 << 9], n: 0 };
            let _ = core::fmt::write(&mut l, format_args!("display: ambient: the chip's window at SYNC_DELAY A#{} ({} us after VSYNC), A#{} ns; ASTEP A#{} ATIME A#{}; the panel's leak taken at 1/64 of its plateau, measured at SYNC_DELAY A#{}{}\n", chip.sync_delay, (chip.sync_delay as f32 * OSC_NS * (1. / 1000.)) as u32, itime as u32, chip.astep, chip.atime, DIP_DELAY, if chip.sync_delay == DIP_DELAY { "" } else { ": NOT this window, the leak is off until measured here" }));
            say(&l.buf[..l.n]);
        }
        // WHY the smooth positive part: a luminance the leak overshot is under 0, where the counts' weight is near 0 anyway; (x + √(x² + ε²)) / 2 keeps a ratio finite (ε 2^-24 W/m² per nm, under a hundredth of a lux) with no kink.
        let pos = |x: f32| (x + libm::sqrtf(x * x + (1. / (1u32 << 24) as f32) * (1. / (1u32 << 24) as f32))) * 0.5;
        let lum = |v: [f32; 3]| vsf::colour::convert::vsf_rgb_to_photopic_f32(v[0], v[1], v[2]);
        // Wideband over clear, C∞ thru a clear of nothing: w · c / (c² + 1) is w / c where clear is many counts and 0 where it is none (a dark room, where the counts' weight is near 0).
        let wc = amb[4] * amb[0] / (amb[0] * amb[0] + 1.);
        let beta = 0.5 * (1. + libm::tanhf((wc - BLEND_MID) / BLEND_SCALE));
        // The LEDs' and the sky's piece: VSF RGB, its luminance, its colour at unit luminance.
        let rgb_led: [f32; 3] = core::array::from_fn(|r| (0..5).map(|c| TO_VSF[r][c] * amb[c]).sum());
        let y_led = lum(rgb_led);
        let unit_led: [f32; 3] = core::array::from_fn(|k| rgb_led[k] / pos(y_led));
        // The filament's piece: its chromaticity at this wideband over clear, its VSF RGB with the sum `FIL_SUM` a clear count, its luminance and its colour at unit luminance.
        let (fr, fg) = fil_rg(wc);
        let fil = [fr, fg, 1. - fr - fg].map(|v| v * FIL_SUM * amb[0]);
        let y_fil = lum(fil);
        let unit_fil: [f32; 3] = core::array::from_fn(|k| fil[k] / pos(y_fil));
        // The blend: the colour at unit luminance and the luminance, each the two pieces' by the blend's weight.
        let unit_rgb: [f32; 3] = core::array::from_fn(|k| (1. - beta) * unit_led[k] + beta * unit_fil[k]);
        let y = (1. - beta) * y_led + beta * y_fil;
        let rgb: [f32; 3] = core::array::from_fn(|k| unit_rgb[k] * y);
        // The illuminance the paper white follows: the blend's, with the panel's light already off.
        let lux = LUX_PER_E * y;
        // The quanta the weight reads: each channel's counts after the leak at its own gain, over the integrations its level stands on (room.rs `thin` is one over them: 1 at the read after a switched light, thousands in a still room), at most `WEIGHT_INTEGRATIONS`, the two joined as 1 / (1/n + 2^-7).
        let quanta: [f32; 4] = core::array::from_fn(|c| amb[c] / share(c) / rate / (took.thin[c] + 1. / WEIGHT_INTEGRATIONS));
        let w = weight(&quanta);
        // The illuminant's VSF RGB at unit luminance, its chromaticity blended toward E's (1, 1, 1) by the counts' weight: a blend of two unit-luminance triples keeps unit luminance.
        let gains: [f32; 3] = core::array::from_fn(|k| 1. + w * (unit_rgb[k] - 1.));
        let pv = paper_v(lux);
        MADE.fetch_add(1, Ordering::Relaxed);
        MADE_AT.store(ferros_sys::now(), Ordering::Release);
        // Published, and the render thread rung, when the room's white moved by a code of the panel's from the one last sent (room.rs `code_moved`, the WHY and the PROOF there), in every mode, so a switch into paper or ambient finds the room as it is to that code.
        let white: [f32; 3] = gains.map(|g| g * crate::brightness_f(pv).0);
        let moved = held.is_none_or(|h| room::code_moved(&white, &h, gm));
        if moved {
            held = Some(white);
            publish(&Est { gains, lux, weight: w });
            moves += 1;
            MOVED.fetch_add(1, Ordering::Relaxed);
            crate::ring_bell();
        }
        let made_us = ferros_sys::us_since(t0);
        // The read's age at this line and the read before it: a change of the room this read shows began inside the second span, and went to the present the first span after its read.
        let read_us = ferros_sys::us_since(chip.at);
        let before_us = if read_before == 0 { 0 } else { ferros_sys::us_since(read_before) - read_us };
        read_before = chip.at;
        // The integrations clear's level stands on, for the lines.
        let behind = 1. / (took.thin[0] + 1. / (1u32 << 24) as f32);
        // The kept line (the flash log, which a later read of the device still holds): the first estimate after the white left absolute, and each one that stands a stop or a quarter of a gain from the last kept (`KEEP_V`, `KEEP_GAIN`).
        // It says what the estimate was made from, so one reading tells a room that moved from a sensor that reads the panel: the dark window's levels at code 8, the leak's model taken off them and what the panel shows over the sensor, the panel's setting, the lit window's clear and the sensors' solved room and panel beside them.
        // A gain that is no finite number compares as never moved, so its coming and its going are each kept.
        let odd = gains.iter().any(|g| !g.is_finite());
        if mode == ferros_sys::WHITE_ABSOLUTE {
            kept = None;
        } else if kept.is_none_or(|(m0, v0, g0, odd0)| m0 != mode || odd0 != odd || libm::fabsf(pv - v0) >= KEEP_V || (0..3).any(|k| libm::fabsf(gains[k] - g0[k]) >= KEEP_GAIN)) {
            kept = Some((mode, pv, gains, odd));
            // WHY the length test: the lit block and the solution are another process's publish, and a sensors process from before the pair (2026-12-05) publishes without them; the buffer's tail would then be read as a window of no integrations.
            let (lit, sol) = if len >= light::PAIR_WORDS { (light::lit(&words), light::solved(&words)) } else { (None, None) };
            // 2^11 bytes: the line with its lit part runs past the console line's 2^9.
            let mut l = Line::<{ 1 << 11 }> { buf: [0; 1 << 11], n: 0 };
            let _ = core::fmt::write(
                &mut l,
                format_args!(
                    "display: ambient kept: {} chip A#{} (A#{} integrations this read, the level a mean of A#{}, codes G#{:X}, window A#{} ns): at code 8 clear {:.2} red {:.2} green {:.2} blue {:.2} wideband {:.2}, the leak's model clear {:.4} red {:.4} green {:.4} blue {:.4} with the panel over the sensor showing red {:.3} green {:.3} blue {:.3} of full; lux {:.2} weight {:.3} blend {:.3} illuminant {:.3} {:.3} {:.3} white {:.3} cd/m2; in force white {:.3} cd/m2 on a panel peak {:.1} cd/m2, the panel sent A#{} settings, the last HBM A#{} DBV A#{}; estimates A#{} sent A#{}; the read A#{} us old, the one before A#{} us earlier; this read against the level, 1 for noise, brightness {:.1} (its gate took {:.3}) channels {:.1} ({:.3}), the chip's noise {:.2} {:.2} {:.2} {:.2} {:.2} of the model's",
                    if mode == ferros_sys::WHITE_PAPER { "paper" } else { "ambient" },
                    chip.total,
                    chip.frames,
                    behind as u32,
                    chip.gains.iter().rev().fold(0u32, |a, &g| a << 4 | g as u32),
                    itime as u32,
                    g8[0],
                    g8[1],
                    g8[2],
                    g8[3],
                    g8[4],
                    lk[0],
                    lk[1],
                    lk[2],
                    lk[3],
                    shown[0],
                    shown[1],
                    shown[2],
                    lux,
                    w,
                    beta,
                    gains[0],
                    gains[1],
                    gains[2],
                    crate::brightness_f(pv).0,
                    crate::brightness_f(f32::from_bits(WHITE_V.load(Ordering::Acquire))).0,
                    f32::from_bits(PANEL_NITS.load(Ordering::Acquire)),
                    crate::PANEL_SENT.load(Ordering::Relaxed),
                    crate::PANEL_SENT_LAST.load(Ordering::Acquire) >> 16 & 1,
                    crate::PANEL_SENT_LAST.load(Ordering::Acquire) as u16,
                    MADE.load(Ordering::Relaxed),
                    MOVED.load(Ordering::Relaxed),
                    read_us,
                    before_us,
                    took.tl[0],
                    took.gatel[0],
                    took.t[0],
                    took.gate[0],
                    levels.loud[0],
                    levels.loud[1],
                    levels.loud[2],
                    levels.loud[3],
                    levels.loud[4],
                ),
            );
            if let (Some(li), Some(so)) = (lit, sol) {
                // The lit window's newest read (a FIFO read's integrations, the chip's counts over them at its own code), the dark window's newest read beside it in the same terms, and the pair's solution at code 8.
                let _ = core::fmt::write(&mut l, format_args!("; dark window A#{} integrations clear A#{} at code A#{}; lit window A#{} integrations clear A#{} at code A#{}; solved room clear {:.2} panel clear {:.2}", chip.frames, chip.sums[0], chip.gains[0], li.frames, li.sums[0], li.gains[0], so.room[0], so.panel[0]));
            }
            let _ = core::fmt::write(&mut l, format_args!("\n"));
            ferros_sys::console_flash(grants, &l.buf[..l.n]);
        }
        // The console line (the Log page reads it): the first estimate after the white left absolute, and each one sent that stands a visible step from the last line's (`STEP_V`, `STEP_GAIN`); never one a read.
        if mode == ferros_sys::WHITE_ABSOLUTE {
            said = None;
        } else if said.is_none_or(|(m0, v0, g0)| m0 != mode || (moved && (libm::fabsf(pv - v0) >= STEP_V || (0..3).any(|k| libm::fabsf(gains[k] - g0[k]) >= STEP_GAIN)))) {
            said = Some((mode, pv, gains));
            let sum = rgb[0] + rgb[1] + rgb[2];
            let mut l = Line { buf: [0; 1 << 9], n: 0 };
            let _ = core::fmt::write(
                &mut l,
                format_args!(
                    "display: ambient {} A#{}: r {:.4} g {:.4} lux {:.2} gains G#{:X} window A#{} ns of A#{} weight {:.3} wide/clear {:.2} blend {:.3} ir A#{} A#{} leak clear {:.2} of {:.2} illuminant {:.3} {:.3} {:.3} white {:.1} cd/m2, sent A#{} times since the last line, made in A#{} us; the read A#{} us old, the one before A#{} us earlier; this read against the level brightness {:.1} channels {:.1}, taken {:.2} {:.2}\n",
                    if mode == ferros_sys::WHITE_PAPER { "paper" } else { "ambient" },
                    chip.total,
                    rgb[0] / sum,
                    rgb[1] / sum,
                    lux,
                    chip.gains.iter().rev().fold(0u32, |a, &g| a << 4 | g as u32),
                    itime as u32,
                    behind as u32,
                    w,
                    wc,
                    beta,
                    chip.sums[6],
                    chip.sums[7],
                    lk[0] * rate,
                    at8[0],
                    gains[0],
                    gains[1],
                    gains[2],
                    crate::brightness_f(target(mode, ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS)).v).0,
                    core::mem::take(&mut moves),
                    made_us,
                    read_us,
                    before_us,
                    took.tl[0],
                    took.t[0],
                    took.gatel[0],
                    took.gate[0],
                ),
            );
            say(&l.buf[..l.n]);
        }
    }
}
