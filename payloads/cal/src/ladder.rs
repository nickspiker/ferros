//! The gain ladder (version 14; owner, 2026-12-04: "So use the display"): the front light sensor's gain steps per channel measured with the panel as the light source, one tap on ladder running it whole.
//!
//! - **The square**: `SIDE` px on a side on the Pro's glass (scaled by the glass) about the leak's measured peak (`CENTRE`, ambient.rs `LEAK`'s bump at x 425, y 199), lit at the panel's own code (`window::PANEL`), everything else black.
//! - **The steps**: the light a quarter stop down each step, the code 1023 · 2^(−k/4)^(1/γ) in the panel's 10-bit codes (γ the display's panel power law, odt.rs `gamma`: 2.19 on husky, 2.23 on akita), from k 0 while the code is at least `CODE_END` (8-bit 12): 39 steps on husky.
//! - **Four ladders**: white, then red, green and blue alone, so each channel's gain steps are visited under a light that drives it.
//! - **Settled**: a step is read once three raw samples in a row, each stamped by the AoC a whole integration time (raw float 8) after the step's show, carry the same gain word (raw float 7), agree on clear (raw float 1) within a quarter count or a 64th of it, and span at least one integration time between the first and the last of them, so the counts are from integrations wholly at this code with the gain settled (version 16: at HBM the AoC integrates 1.6 s and reports twice a second, so three agreeing reports in a row were a second of overlapping windows, and every step of the first run came out unsettled); at `MOST` samples the newest is taken and marked " (unsettled)".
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
/// The gain word's float, clear's, the integration time's (microseconds), and the most samples a step waits for them to hold still: 2^6 (32 s at the AoC's two reports a second; a step needs two integration times after its show, then a run spanning another, about 6 s at 1.6 s, and a gain change starts the run again).
const GAIN_WORD: usize = 7;
const CLEAR: usize = 1;
const ITIME: usize = 8;
const MOST: usize = 1 << 6;
/// The samples a run must hold (at the AoC's two reports a second, over at least one integration time), and how far apart on clear (a quarter count, or a 64th of the count).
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
    let (_, _, _, dbv) = panel::brightness(ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS));
    // The AoC's 200 ms bucket (its registry's itime_table_brightness 624 855 1063 1550 3307 4096 and itime_table: 200 ms from DBV 1550 up to 3306; 1.6 s at HBM): at 1.6 s the AoC's gain control hunted every window at the ladder's light, its word flipping among four settings and the counts with it, and the word named a window other than the one it came with (versions 14 to 19 on the Pro, 2026-12-04 night); at 200 ms every calibration so far settled in two or three samples. Brightness 108 puts husky's panel near DBV 3000.
    if !(1550..3307).contains(&dbv) {
        return Err("the panel's DBV is outside the AoC's 200 ms bucket (1550 to 3306): set the slider so the panel sits there (brightness 108 on the Pro, absolute or ambient)");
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
        "cal: ladder: DBV A#{dbv} (the AoC's 200 ms bucket) brightness pref A#{} white A#{}, gamma {}, A#{steps} steps a ladder, square x A#{cx} y A#{cy} s A#{side}; {}\n",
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
    let mut newest = light::EMPTY;
    // The run: the samples since the last gain change or the last count outside the run's band, its first stamp, its gain word, and the band of clear counts it has held (`lo` and `hi` are the band's ends, a statistic, not a constraint on any value).
    let (mut n, mut run_from, mut word, mut lo, mut hi) = (0usize, 0u64, 0f32, 0f32, 0f32);
    for i in 0..MOST {
        if let Err(why) = held() {
            sw.say(&alloc::format!("cal: ladder: {why}\n"));
            return Err(Stopped(false));
        }
        newest = sw.fresh(1)?.pop().unwrap()[light::RAW];
        // The integration time in the clock's ticks, from the report itself (1.6 s at HBM, where the ladder runs; the sweep's own settle is the 200 ms report's quarter second).
        let itime = (newest.raw[ITIME] as u64) * ferros_sys::freq() / 1_000_000;
        // A report stamped under two integration times after the show carries the code before: the AoC's report names the gain it has just set while its counts are the window before (version 16's run on the Pro: 190 counts at gain 9 where a settled gain 9 reads about 400), so a window wholly at this code is the second one after the show; skipped, the run untouched.
        if newest.at < sw.shown_at + 2 * itime {
            continue;
        }
        let clr = newest.raw[CLEAR];
        // Every sample on the console (version 19), the stamp in the clock's ticks since the show: the AoC's behaviour within a step, which the step lines alone cannot show.
        sw.say(&alloc::format!("cal: ladder sample {name} A#{k} A#{} ticks after the show, gains A#{} clear {clr} red {} green {} blue {}\n", newest.at - sw.shown_at, newest.raw[GAIN_WORD] as u32, newest.raw[2], newest.raw[3], newest.raw[4]));
        // WHY the larger of the two: a quarter count is the report's own quantum and the floor at a few counts; at hundreds of counts over 1.6 s the shot noise is more than a quarter count, and a 64th (1.6 percent) is under the matrix's own error.
        let within = if clr / (1 << 6) as f32 > WITHIN { clr / (1 << 6) as f32 } else { WITHIN };
        // The run starts again at a gain change or at a count outside its band: a window still partly at the code before, or made at the gain before (the AoC reports twice a second over a 1.6 s window, so three reports in a row can be one window read three times; version 17 took those as settled and read a third of the true count at gain 10).
        if n == 0 || newest.raw[GAIN_WORD] != word || clr > lo + within || clr < hi - within {
            run_from = newest.at;
            word = newest.raw[GAIN_WORD];
            lo = clr;
            hi = clr;
            n = 0;
        }
        if clr < lo {
            lo = clr;
        }
        if clr > hi {
            hi = clr;
        }
        n += 1;
        let mut rows = [String::new(), String::new(), String::new()];
        let _ = write!(rows[0], "ladder {name} A#{k} of A#{steps}  code A#{c}  sample A#{}  run A#{n}", i + 1);
        rows[1].push_str("gains ");
        float(&mut rows[1], newest.raw[GAIN_WORD], 8);
        rows[1].push_str("  itime ");
        float(&mut rows[1], newest.raw[8], 8);
        for (f, label) in [(1, "clear "), (2, "  red "), (3, "  green "), (4, "  blue ")] {
            rows[2].push_str(label);
            float(&mut rows[2], newest.raw[f], 6);
        }
        readout(sw, button, [&rows[0], &rows[1], &rows[2]]);
        // Settled: the band held over at least one whole integration time, so a window made wholly at this code and gain lies inside the run.
        if n >= AGREE && newest.at >= run_from + itime {
            return Ok((newest, false));
        }
    }
    Ok((newest, true))
}
