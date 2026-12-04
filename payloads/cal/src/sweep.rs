//! The panel's own light at the front sensor, mapped (owner, 2026-12-03: "in current said dark room in a radial pattern at max brightness to cut down on time needed"): one tap on sweep runs it whole.
//!
//! - **Floor**: the glass black, two fresh raw samples (`cal: sweep floor`).
//! - **Full fields** (version 4): the whole window white, then red, green and blue alone, two fresh samples each (`cal: sweep white`, `white-red`, `white-green`, `white-blue`), then black: each primary's total leak, for the normalisation.
//! - **Find** (version 3, owner: "can do horizontal and vertical bands too"): white vertical bands the coarse size wide (`COARSE_LOG`: a 32nd of the width) down the whole top third, stepped across the width, then horizontal bands the coarse size tall across the whole width, stepped down the top third, each shown alone on black, two fresh samples each (`cal: sweep band v|h`); the band whose response (version 5: raw float 0, the lux, less the floor's, the sum of floats 1 to 6 the tiebreak) is largest gives the column, then the row: the sensor's centre.
//! - **Rings**: the centre patch, then rings about it, radius stepping by the ring's patch size, one patch per patch width of circumference and at least 8: fine patches (`FINE_LOG`: a 64th of the width, half the coarse) while the radius is under two coarse patches (`FINE_OUT`), coarse past it. Each patch red, then green, then blue alone at the panel's full code, two fresh samples each (`cal: sweep red|green|blue`).
//! - **End**: the first ring in which every patch, every primary, reads within the floor's noise (twice the spread of its two samples on the lux and on the counts' sum, the sum's at least a quarter count), or a ring with no patch left on the glass: `cal: sweep done`. A finger landing anywhere in the window, or the window going behind, stops it (`cal: sweep stopped at ring`).
//!
//! The patches are the panel's own codes: the window is shown as `BAKED` while the sweep runs (each channel the panel's code, Q16 of its top, 65472 the top), no dither, square edges, everything else black.
//! Fresh: a raw sample (type 54) new to the mailbox, stamped by the AoC at least `SETTLE` after the patch was shown (its integration, 200 ms by the raw report's float 8 as guessed, all after the show), when the AoC's stamps are on ferros's counter; else, by count alone, the first new sample after a show is passed over.
//! No timer: every wait is on the main thread's bell, which the mailbox's thread rings at each publish.

use super::{float, light, read_box, saturated, Surf, View, BEHIND, BELL, S_VIEW, STOP};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::Ordering;
use ferros_sys::window;

/// The coarse patch, a 2^-5 of the width (42 px on the Pro), and the fine, a 2^-6 (21 px), half of it (version 5, the owner's).
const COARSE_LOG: u32 = 5;
const FINE_LOG: u32 = 6;
/// The raw report's floats the leak is read on (version 5, from the Pro's first sweep, 2026-12-03): float 0, the lux, first; the channel counts, floats 1 to 6 in quarter steps, summed, as the tiebreak. Floats 3 to 6 alone stayed at single quarter steps and found no band.
const LUX: usize = 0;
const COUNTS: core::ops::Range<usize> = 1..7;
/// The least noise on the counts' sum: a quarter count, their step.
const SUM_STEP: f32 = 0.25;
/// The fine rings run out to this many coarse patches of radius.
const FINE_OUT: usize = 2;
/// The fewest patches a ring holds.
const RING_LEAST: usize = 1 << 3;
/// The panel's top code in a `BAKED` pixel's channel (the display's bake.rs `TOP`), and the no-dither bit.
const TOP: u64 = 65472;
const NO_DITHER: u64 = 1 << 48;
/// The primaries at the top code: red, green, blue (bits 0-15, 16-31, 32-47).
const PRIMARIES: [(&str, u64); 3] = [("red", TOP), ("green", TOP << 16), ("blue", TOP << 32)];
const WHITE: u64 = TOP | TOP << 16 | TOP << 32;

/// Why a sweep ended early.
struct Stopped;

/// The sweep's state: where it draws, which mailbox, how freshness is told.
struct Sweep {
    grants: u64,
    display: u64,
    base: u64,
    w: usize,
    h: usize,
    view: Option<View<S_VIEW>>,
    /// The AoC's stamps are on ferros's counter (checked at the start).
    stamped: bool,
    /// The patch on the glass now: its box.
    lit: Option<(usize, usize, usize, usize)>,
    /// When it was shown, on the counter.
    shown_at: u64,
    /// The raw block's sample count last taken.
    last: u32,
    ring: usize,
}

/// The integration a sample must lie wholly after the show by: 2^-2 s, over the 200 ms the raw report's float 8 is guessed to be.
fn settle() -> u64 {
    ferros_sys::freq() >> 2
}

impl Sweep {
    fn say(&self, s: &str) {
        ferros_sys::console(self.grants, s.as_bytes());
    }

    /// The patch of side `s` centred on (x, y), in `code`, the last one gone, shown; its centre once clipped to the glass, None when none of it is on the glass (nothing shown).
    fn show(&mut self, x: i64, y: i64, s: usize, code: u64) -> Option<(usize, usize)> {
        let half = (s >> 1) as i64;
        self.show_box(x - half, y - half, x - half + s as i64, y - half + s as i64, code)
    }

    /// The box [x0, x1) by [y0, y1) in `code`, the last one gone, shown; as `show`.
    fn show_box(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, code: u64) -> Option<(usize, usize)> {
        if x1 <= 0 || y1 <= 0 || x0 >= self.w as i64 || y0 >= self.h as i64 {
            return None;
        }
        // WHY the bounds: a ring's patches reach past the glass's edges; each is drawn as far as the glass goes, never into another row or past the surface.
        let (x0, y0) = (if x0 < 0 { 0 } else { x0 as usize }, if y0 < 0 { 0 } else { y0 as usize });
        let (x1, y1) = (if x1 > self.w as i64 { self.w } else { x1 as usize }, if y1 > self.h as i64 { self.h } else { y1 as usize });
        let mut changed = (x0, y0, x1, y1);
        if let Some((a0, b0, a1, b1)) = self.lit.take() {
            for yy in b0..b1 {
                Surf::fill64(window::PORCH + ((yy * self.w + a0) * 8) as u64, (a1 - a0) as u64, 0);
            }
            changed = (changed.0.min(a0), changed.1.min(b0), changed.2.max(a1), changed.3.max(b1));
        }
        for yy in y0..y1 {
            Surf::fill64(window::PORCH + ((yy * self.w + x0) * 8) as u64, (x1 - x0) as u64, code | NO_DITHER);
        }
        self.lit = Some((x0, y0, x1, y1));
        self.present(changed);
        Some((((x0 + x1) >> 1), ((y0 + y1) >> 1)))
    }

    /// The box `c` presented, the window as `BAKED`.
    fn present(&mut self, c: (usize, usize, usize, usize)) {
        window::show_full(self.display, self.base, 0, 0, self.w as u16, self.h as u16, window::APP, window::BAKED, (c.0 as u16, c.1 as u16, (c.2 - c.0) as u16, (c.3 - c.1) as u16), window::OPAQUE);
        self.shown_at = ferros_sys::now();
    }

    /// The next `n` fresh raw samples, asleep on the bell between publishes; Stopped by a finger, the window going behind, or the mailbox gone.
    fn fresh(&mut self, n: usize) -> Result<Vec<light::Block>, Stopped> {
        let mut got = Vec::new();
        let mut pass = !self.stamped;
        loop {
            let seen = BELL.load(Ordering::Acquire);
            if STOP.load(Ordering::Acquire) || BEHIND.load(Ordering::Acquire) {
                return Err(Stopped);
            }
            match read_box(&self.view) {
                Ok(b) => {
                    let raw = b[light::RAW];
                    if raw.samples != self.last {
                        self.last = raw.samples;
                        let after = if self.stamped { raw.at >= self.shown_at + settle() } else { !core::mem::replace(&mut pass, false) };
                        if after {
                            got.push(raw);
                            if got.len() == n {
                                return Ok(got);
                            }
                        }
                    }
                }
                Err(why) => {
                    self.say(&alloc::format!("cal: sweep: {why}\n"));
                    return Err(Stopped);
                }
            }
            ferros_sys::wait_world(&BELL, seen, 0);
        }
    }

    /// One line: `head`, the sample's number and stamp, then its floats with `sat` marks.
    fn line(&self, head: &str, b: &light::Block) {
        let mut s = String::new();
        let _ = write!(s, "cal: sweep {head} A#{} aoc A#{}:", b.samples, b.aoc_ns);
        for (i, &f) in b.kept().iter().enumerate() {
            s.push(' ');
            float(&mut s, f, 6);
            if saturated(light::RAW, i, b) {
                s.push_str(" sat");
            }
        }
        s.push('\n');
        self.say(&s);
    }
}

/// A sample's response over the floor: the lux (float `LUX`) less the floor's, and the counts' sum (floats `COUNTS`) less the floor's.
fn response(b: &light::Block, floor: (f32, f32)) -> (f32, f32) {
    (b.raw[LUX] - floor.0, COUNTS.map(|i| b.raw[i]).sum::<f32>() - floor.1)
}

/// Whether response `a` is above `b`: the lux first, the counts' sum when the lux ties.
fn above(a: (f32, f32), b: (f32, f32)) -> bool {
    a.0 > b.0 || (a.0 == b.0 && a.1 > b.1)
}

/// Whether a response rose past the floor's noise on either.
fn rose(r: (f32, f32), noise: (f32, f32)) -> bool {
    r.0 > noise.0 || r.1 > noise.1
}

/// The sweep, whole: floor, find, rings, done; the caller draws the working window again after.
pub fn run(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>) {
    let mut sw = Sweep { grants, display, base, w, h, view: *view, stamped: false, lit: None, shown_at: 0, last: 0, ring: 0 };
    let stop = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
    sw.say(&alloc::format!("cal: sweep brightness pref A#{stop} (stops below the top; 255 unset, the display uses 2)\n"));
    if stop != 0 {
        sw.say("cal: sweep note: brightness is not at the top dot; the leak map is at this stop\n");
    }
    // The AoC's stamps on ferros's counter: the newest raw sample's within the last 2^2 s and not ahead of now by more than a second.
    let now = ferros_sys::now();
    let f = ferros_sys::freq();
    if let Ok(b) = read_box(view) {
        let raw = b[light::RAW];
        sw.last = raw.samples;
        sw.stamped = raw.samples != 0 && raw.at < now + f && raw.at + (f << 2) > now;
    }
    sw.say(if sw.stamped { "cal: sweep: fresh by the AoC's stamps, a sample wholly after its patch's show\n" } else { "cal: sweep: the AoC's stamps are not on the counter here; fresh by count, the first sample after a show passed over\n" });
    // Black, as working values are black too, then the window as panel codes.
    Surf::fill64(window::PORCH, (w * h) as u64, 0);
    sw.present((0, 0, w, h));
    match sweep(&mut sw) {
        Ok(()) => {}
        Err(Stopped) => sw.say(&alloc::format!("cal: sweep stopped at ring A#{}\n", sw.ring)),
    }
}

fn sweep(sw: &mut Sweep) -> Result<(), Stopped> {
    let (w, h) = (sw.w, sw.h);
    // The floor.
    let floor = sw.fresh(2)?;
    for b in &floor {
        sw.line("floor", b);
    }
    let mut mean = [0f32; light::FLOATS];
    for i in 0..light::FLOATS {
        mean[i] = (floor[0].raw[i] + floor[1].raw[i]) * 0.5;
    }
    let sums = [COUNTS.map(|i| floor[0].raw[i]).sum::<f32>(), COUNTS.map(|i| floor[1].raw[i]).sum::<f32>()];
    let base = (mean[LUX], (sums[0] + sums[1]) * 0.5);
    let d = (sums[0] - sums[1]).abs() * 2.;
    // WHY the floor of a quarter count on the sum: the counts come in quarter steps, and a floor whose two samples agree would read a single step's flicker as light, so no ring would ever end.
    let noise = ((floor[0].raw[LUX] - floor[1].raw[LUX]).abs() * 2., if d < SUM_STEP { SUM_STEP } else { d });
    // The full fields (owner, 2026-12-03): white, then each primary alone, over the whole window, two fresh samples each, then black again: each primary's total leak, for the normalisation.
    for (name, code) in [("white", WHITE), ("white-red", PRIMARIES[0].1), ("white-green", PRIMARIES[1].1), ("white-blue", PRIMARIES[2].1)] {
        sw.show_box(0, 0, w as i64, h as i64, code);
        for b in sw.fresh(2)? {
            sw.line(name, &b);
        }
    }
    sw.lit.take();
    Surf::fill64(window::PORCH, (w * h) as u64, 0);
    sw.present((0, 0, w, h));
    // Find (owner, 2026-12-03: "can do horizontal and vertical bands too"): white vertical bands a coarse patch wide down the whole top third, stepped across the width, give the column; then white horizontal bands a coarse patch tall across the whole width, stepped down the top third, give the row.
    let coarse = w >> COARSE_LOG;
    let third = (h / 3) as i64;
    let mut best_v = ((f32::MIN, f32::MIN), 0usize);
    let mut x = 0;
    while x < w {
        sw.ring = 0;
        if let Some((cx, _)) = sw.show_box(x as i64, 0, (x + coarse) as i64, third, WHITE) {
            for b in sw.fresh(2)? {
                sw.line(&alloc::format!("band v at A#{cx} s A#{coarse}"), &b);
                let r = response(&b, base);
                if above(r, best_v.0) {
                    best_v = (r, cx);
                }
            }
        }
        x += coarse;
    }
    let mut best = ((f32::MIN, f32::MIN), best_v.1, 0usize);
    let mut y = 0;
    while (y as i64) < third {
        if let Some((_, cy)) = sw.show_box(0, y as i64, w as i64, (y + coarse) as i64, WHITE) {
            for b in sw.fresh(2)? {
                sw.line(&alloc::format!("band h at A#{cy} s A#{coarse}"), &b);
                let r = response(&b, base);
                if above(r, best.0) {
                    best = (r, best_v.1, cy);
                }
            }
        }
        y += coarse;
    }
    if !rose(best_v.0, noise) || !rose(best.0, noise) {
        sw.say(&alloc::format!("cal: sweep find: no band rose above the floor's noise on raw float A#{LUX} or the sum of floats A#{} to A#{}; no centre, stopped\n", COUNTS.start, COUNTS.end - 1));
        return Ok(());
    }
    let (cx, cy) = (best.1 as i64, best.2 as i64);
    sw.say(&alloc::format!("cal: sweep centre x A#{cx} y A#{cy}: raw float A#{LUX} {} and the sum of floats A#{} to A#{} {} over the floor (column), {} and {} (row)\n", best_v.0 .0, COUNTS.start, COUNTS.end - 1, best_v.0 .1, best.0 .0, best.0 .1));
    // The rings: ring 0 the centre patch, then fine rings while the radius is under a coarse patch, coarse past it.
    let fine = w >> FINE_LOG;
    let (mut radius, mut patches) = (0usize, 0usize);
    for ring in 0.. {
        sw.ring = ring;
        let s = if radius < coarse * FINE_OUT { fine } else { coarse };
        let n = if ring == 0 { 1 } else { let c = (core::f32::consts::TAU * radius as f32 / s as f32) as usize; if c > RING_LEAST { c } else { RING_LEAST } };
        let (mut on_glass, mut quiet) = (0usize, true);
        for k in 0..n {
            let a = core::f32::consts::TAU * k as f32 / n as f32;
            let (px, py) = (cx + (radius as f32 * libm::cosf(a)) as i64, cy + (radius as f32 * libm::sinf(a)) as i64);
            for &(name, code) in PRIMARIES.iter() {
                let Some((x, y)) = sw.show(px, py, s, code) else { continue };
                if name == "red" {
                    on_glass += 1;
                    patches += 1;
                }
                for b in sw.fresh(2)? {
                    sw.line(&alloc::format!("{name} x A#{x} y A#{y} s A#{s}"), &b);
                    let r = response(&b, base);
                    if r.0.abs() > noise.0 || r.1.abs() > noise.1 {
                        quiet = false;
                    }
                }
            }
        }
        if on_glass == 0 || (ring > 0 && quiet) {
            let mut fl = String::new();
            for &v in mean.iter() {
                fl.push(' ');
                float(&mut fl, v, 6);
            }
            let why = if on_glass == 0 { "the ring left the glass" } else { "the ring read within the floor's noise" };
            sw.say(&alloc::format!("cal: sweep done: rings A#{}, patches A#{patches}, floor{fl} ({why})\n", ring + 1));
            return Ok(());
        }
        radius += s;
    }
    Ok(())
}
