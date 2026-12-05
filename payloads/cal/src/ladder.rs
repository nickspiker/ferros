//! The gain ladder (version 14; owner, 2026-12-04: "So use the display"): the front light sensor's gain steps per channel measured with the panel as the light source, one tap on ladder running it whole.
//!
//! - **The square**: `SIDE` px on a side on the Pro's glass (scaled by the glass) about the leak's measured peak (`CENTRE`, ambient.rs `LEAK`'s bump at x 425, y 199), lit at the panel's own code (`window::PANEL`), everything else black.
//! - **The steps**: the light a quarter stop down each step, the code 1023 · 2^(−k/4)^(1/γ) in the panel's 10-bit codes (γ the display's panel power law, odt.rs `gamma`: 2.19 on husky, 2.23 on akita), from k 0 while the code is at least `CODE_END` (8-bit 12): 39 steps on husky.
//! - **Four ladders**: white, then red, green and blue alone, so each channel's gain steps are visited under a light that drives it.
//! - **Settled**: a step is read once three fresh raw samples in a row carry the same gain word (raw float 7) and agree within a quarter count on clear (raw float 1); at `MOST` samples the newest is taken and marked " (unsettled)".
//! - **The line**: `cal: ladder <colour> A#k eagle A#t code A#c light L raw A#n aoc A#ns: f0 .. f13`, the floats as a capture prints them (`block_line`).
//! - **The brightness**: Cal holds no Settings right, so it cannot set the brightness; it checks instead that the DBV the sensors process tells the AoC (by the display's own law, panel.rs, as payloads/sensors `panel_dbv`) is high brightness mode, DBV 4095, and that the white is not relative (which follows the room's lux, and so the ladder's own light), before the run and at every sample, and stops saying why when not, so the AoC's integration time never moves under the ladder.
//! - **The readout**: three rows where the buttons sit (the step, the gains and itime, the newest counts), redrawn at each sample.
//!
//! No timer: every wait is the sweep's, on the main thread's bell, which the mailbox's thread rings at each publish. A finger anywhere in the window, or the window going behind, stops it.

use super::sweep::{block_line, eagle_ns, Stopped, Sweep, NO_DITHER, PRIMARIES, TOP, WHITE};
use super::{band, float, light, panel, Button, Surf, View, LABEL, ROWS, S_VIEW};
use alloc::string::String;
use core::fmt::Write;
use ferros_sys::window;

/// The leak's measured peak on the Pro's glass (ambient.rs, from Cal's grid sweep of 2026-12-04), and that glass.
const CENTRE: (usize, usize) = (425, 199);
const GLASS: (usize, usize) = (1344, 2992);
/// The square's side on that glass: 160 px, about the kept leak squares' extent (346 to 493 across, 115 to 262 down).
const SIDE: usize = 160;
/// The panel's top 10-bit code, and the ladder's end: a step is taken while its code is at least 48 (8-bit 12).
const CODE_TOP: f32 = 1023.;
const CODE_END: u32 = 48;
/// A 10-bit code to a `BAKED` channel's Q16 (the display's TOP, 65472, is 1023 · 2^6).
const Q16_SHIFT: u32 = 6;
/// The gain word's float, clear's, and the most samples a step waits for them to hold still: 2^3.
const GAIN_WORD: usize = 7;
const CLEAR: usize = 1;
const MOST: usize = 1 << 3;
/// The samples in a row that must agree, and how far apart on clear (a quarter count).
const AGREE: usize = 3;
const WITHIN: f32 = 0.25;
/// The steps a quarter stop each: 4 a stop.
const QUARTERS: f32 = 4.;

/// The panel's power law (the display's odt.rs `gamma`).
fn gamma() -> f32 {
    if ferros_sys::akita() { 2.23 } else { 2.19 }
}

/// Step k's 10-bit code: the light 2^(−k/4) thru the panel's power law.
fn code(k: usize) -> u32 {
    libm::roundf(CODE_TOP * libm::exp2f(-(k as f32) / (QUARTERS * gamma()))) as u32
}

/// The DBV the AoC is told now (payloads/sensors `panel_dbv`, by the display's law), when it holds the ladder still: high brightness mode, and a white that does not follow the room. Else why not.
fn held() -> Result<u16, &'static str> {
    if ferros_sys::pref(ferros_sys::PREF_WHITE) == ferros_sys::WHITE_RELATIVE && !ferros_sys::akita() {
        return Err("the white is relative, so the DBV told to the AoC follows the room's lux and the ladder's own light: set absolute or ambient in settings");
    }
    let (_, _, hbm, dbv) = panel::brightness(ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS));
    if !hbm {
        return Err("the brightness is below high brightness mode: set the slider at or near the top");
    }
    Ok(dbv)
}

/// The readout's place: the rows where the buttons sit, from the meter's band (y from, y to, first baseline, pitch, text size).
fn place(b: &Button) -> (usize, usize, usize, usize, u16) {
    let (top, pitch) = band(b);
    let y0 = top + (ROWS.len() - 1) * pitch;
    (y0, b.y0 + b.h, y0 + pitch, pitch, b.ru as u16)
}

/// The readout drawn and shown (the window's mode as the ladder shows it, `PANEL`: the grey is read as a code there, dim and far from the sensor); `shown_at` is the square's, untouched.
fn readout(sw: &Sweep, b: &Button, rows: [&str; 3]) {
    let (y0, y1, first, pitch, px) = place(b);
    Surf::fill64(window::PORCH + (y0 * sw.w * 8) as u64, ((y1 - y0) * sw.w) as u64, 0);
    for (i, r) in rows.iter().enumerate() {
        window::text(sw.display, sw.base, b.ru as i16, (first + i * pitch) as i16, px, LABEL, r.as_bytes());
    }
    window::show_full(sw.display, sw.base, 0, 0, sw.w as u16, sw.h as u16, window::APP, window::BAKED, (0, y0 as u16, sw.w as u16, (y1 - y0) as u16), window::OPAQUE | window::PANEL);
}

/// The ladder, whole: four ladders, white, red, green, blue, then black and `cal: ladder done`; the caller draws the working window again after.
pub fn run(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>, button: &Button) {
    let mut sw = Sweep::new(grants, display, base, w, h, view);
    let dbv = match held() {
        Ok(d) => d,
        Err(why) => {
            sw.say(&alloc::format!("cal: ladder refused: {why}\n"));
            return;
        }
    };
    let steps = (0..).take_while(|&k| code(k) >= CODE_END).count();
    let (cx, cy, side) = (CENTRE.0 * w / GLASS.0, CENTRE.1 * h / GLASS.1, SIDE * w / GLASS.0);
    let (x0, y0) = (cx as i64 - (side >> 1) as i64, cy as i64 - (side >> 1) as i64);
    sw.say(&alloc::format!(
        "cal: ladder: DBV A#{dbv} (high brightness mode) brightness pref A#{} white A#{}, gamma {}, A#{steps} steps a ladder, square x A#{cx} y A#{cy} s A#{side}; {}\n",
        ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS),
        ferros_sys::pref(ferros_sys::PREF_WHITE),
        gamma(),
        if sw.stamped { "fresh by the AoC's stamps" } else { "fresh by count" }
    ));
    sw.blank();
    let ladders = [("white", WHITE), PRIMARIES[0], PRIMARIES[1], PRIMARIES[2]];
    for (name, full) in ladders {
        // The ladder's channels as units (`full` is the top code, `TOP`, in each channel it lights), times the step's code in Q16.
        let unit = full / TOP;
        for k in 0..steps {
            sw.at = k;
            let c = code(k);
            sw.show_box(x0, y0, x0 + side as i64, y0 + side as i64, unit * ((c as u64) << Q16_SHIFT) | NO_DITHER);
            match step(&mut sw, button, name, k, steps, c) {
                Ok((b, unsettled)) => {
                    let mut l = String::new();
                    float(&mut l, libm::exp2f(-(k as f32) / QUARTERS), 6);
                    let tail = if unsettled { " (unsettled)" } else { "" };
                    sw.say(&block_line(&alloc::format!("cal: ladder {name} A#{k} eagle A#{} code A#{c} light {l} raw", eagle_ns()), light::RAW, &b, tail));
                }
                Err(Stopped(true)) => {
                    sw.say(&alloc::format!("cal: ladder stopped at {name} A#{k}: a finger or the controls\n"));
                    sw.blank();
                    return;
                }
                Err(Stopped(false)) => {
                    sw.say(&alloc::format!("cal: ladder stopped at {name} A#{k}\n"));
                    sw.blank();
                    return;
                }
            }
        }
    }
    sw.blank();
    sw.say("cal: ladder done\n");
}

/// One step read: fresh raw samples until `AGREE` in a row hold the same gain word and agree on clear within `WITHIN`, the newest answered; at `MOST`, the newest and true. The readout redrawn at each, and the hold checked.
fn step(sw: &mut Sweep, button: &Button, name: &str, k: usize, steps: usize, c: u32) -> Result<(light::Block, bool), Stopped> {
    let mut run: [light::Block; AGREE] = [light::EMPTY; AGREE];
    let mut n = 0usize;
    let mut newest = light::EMPTY;
    for i in 0..MOST {
        if let Err(why) = held() {
            sw.say(&alloc::format!("cal: ladder: {why}\n"));
            return Err(Stopped(false));
        }
        newest = sw.fresh(1)?.pop().unwrap()[light::RAW];
        // The run so far ends at a gain change.
        if n > 0 && run[(n - 1) % AGREE].raw[GAIN_WORD] != newest.raw[GAIN_WORD] {
            n = 0;
        }
        run[n % AGREE] = newest;
        n += 1;
        let mut rows = [String::new(), String::new(), String::new()];
        let _ = write!(rows[0], "ladder {name} A#{k} of A#{steps}  code A#{c}  sample A#{}", i + 1);
        rows[1].push_str("gains ");
        float(&mut rows[1], newest.raw[GAIN_WORD], 8);
        rows[1].push_str("  itime ");
        float(&mut rows[1], newest.raw[8], 8);
        for (f, label) in [(1, "clear "), (2, "  red "), (3, "  green "), (4, "  blue ")] {
            rows[2].push_str(label);
            float(&mut rows[2], newest.raw[f], 6);
        }
        readout(sw, button, [&rows[0], &rows[1], &rows[2]]);
        if n >= AGREE {
            let (lo, hi) = run.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), b| (lo.min(b.raw[CLEAR]), hi.max(b.raw[CLEAR])));
            if hi - lo <= WITHIN {
                return Ok((newest, false));
            }
        }
    }
    Ok((newest, true))
}
