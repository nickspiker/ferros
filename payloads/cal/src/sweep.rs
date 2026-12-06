//! The panel's own light at the front sensor, mapped (owner, 2026-12-03: "in current said dark room in a radial pattern at max brightness to cut down on time needed"): one tap on sweep runs it whole.
//!
//! - **Floor**: the glass black, two fresh raw samples once the gain has settled (`cal: sweep floor`).
//! - **Full fields** (version 4): the whole window white, then red, green and blue alone, two fresh samples each once the gain has settled (version 8: two in a row with the same gain word, raw float 7, at most 8 waited for, else the last two marked " (gain unsettled)") (`cal: sweep white`, `white-red`, `white-green`, `white-blue`), then black: each primary's total leak, for the normalisation.
//! - **Centre** (version 7; owner, 2026-12-04: "Shouldn't need to re zebra the whole screen. we know the area of interest."): the sensor's measured centre (`CENTRE`), scaled to this glass; the band find of versions 3 to 6 is gone.
//! - **Grid** (version 6, from the measured run on the Pro, 2026-12-03: nothing above the noise past 84 px from the centre): fine squares (`FINE_LOG`: a 64th of the width, 21 px) on a pitch of their size over the square `GRID_HALF` squares (168 px) each side of the centre, 16 by 16, each red, then green, then blue alone at the panel's full code, two fresh samples each (`cal: sweep red|green|blue`), the host averaging.
//! - **End**: the whole grid, then `cal: sweep done: grid`; no end test, the extent being the measured reach with margin. A finger landing anywhere in the window, or the window going behind (the controls shown), stops it (`cal: sweep stopped at grid position ...: a finger or the controls`).
//!
//! The patches are the panel's own codes: the window is shown as `BAKED` with the `PANEL` mode bit while the sweep runs (each channel the panel's code, Q16 of its top, 65472 the top; the display's present passes them thru untouched), no dither, square edges, everything else black.
//! Fresh: a raw sample (type 54) new to the mailbox, stamped by the AoC at least `SETTLE` after the patch was shown (its integration, 200 ms by the raw report's float 8 as guessed, all after the show), when the AoC's stamps are on ferros's counter; else, by count alone, the first new sample after a show is passed over.
//! No timer: every wait is on the main thread's bell, which the mailbox's thread rings at each publish.

use super::keep::{Keeper, Shown, Window};
use super::{float, light, read_box, saturated, Surf, View, BEHIND, BELL, S_VIEW, STOP};
use ferros_sys::mailbox::Got;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::Ordering;
use ferros_sys::window;

/// The grid's squares, a 2^-6 of the width (21 px on the Pro; version 5, the owner's).
const FINE_LOG: u32 = 6;
/// The front sensor's centre, measured: x 399, y 189 on the Pro's 1344 by 2992 glass (`CENTRE_ON`), by Cal's sweep on 2026-12-03 evening (its band find, at the top stop with the gain cap at 11), inside Google's registry histogram rectangle for it (335 to 465 by 120 to 270).
/// Scaled by the window's width and height, so another panel's glass keeps the same fraction.
const CENTRE: (u64, u64) = (399, 189);
const CENTRE_ON: (u64, u64) = (1344, 2992);
/// The raw report's packed gain word (float 7; Cal's `RAW_NAMES`), and the most samples a field waits for it to hold still: 2^3.
const GAIN_WORD: usize = 7;
const SETTLE_MOST: usize = 1 << 3;
/// The grid reaches this many fine squares each side of the centre: 8, 168 px on the Pro, twice the measured reach (nothing above the noise past 84 px, 2026-12-03).
const GRID_HALF: usize = 1 << 3;
/// The panel's top code in a `BAKED` pixel's channel (the display's bake.rs `TOP`), and the no-dither bit.
pub(crate) const TOP: u64 = 65472;
pub(crate) const NO_DITHER: u64 = 1 << 48;
/// The primaries at the top code: red, green, blue (bits 0-15, 16-31, 32-47).
pub(crate) const PRIMARIES: [(&str, u64); 3] = [("red", TOP), ("green", TOP << 16), ("blue", TOP << 32)];
pub(crate) const WHITE: u64 = TOP | TOP << 16 | TOP << 32;
/// fluor's white as a `WORKING` pixel: each channel Q14 of white (version 13's held field, thru the present stage as an app's).
const WORKING_WHITE: u64 = 1 << 14 | 1 << 30 | 1 << 46;

/// Why a sweep ended early: a finger or the window going behind (true), or the mailbox (false, said where it happened).
pub(crate) struct Stopped(pub(crate) bool);

/// The sweep's state: where it draws, which mailbox, how freshness is told.
pub(crate) struct Sweep {
    pub(crate) grants: u64,
    pub(crate) display: u64,
    pub(crate) base: u64,
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) view: Option<View<S_VIEW>>,
    /// The AoC's stamps are on ferros's counter (checked at the start).
    pub(crate) stamped: bool,
    /// The patch on the glass now: its box.
    pub(crate) lit: Option<(usize, usize, usize, usize)>,
    /// When it was shown, on the counter.
    pub(crate) shown_at: u64,
    /// The raw block's sample count last taken.
    pub(crate) last: u32,
    /// The grid position under way (0 before the grid).
    pub(crate) at: usize,
    /// The panel's codes in the lit box now (0 black), for what a step keeps.
    pub(crate) code: u64,
}

/// The integration a sample must lie wholly after the show by: 2^-2 s, over the 200 ms the raw report's float 8 is guessed to be.
fn settle() -> u64 {
    ferros_sys::freq() >> 2
}

/// The chip's gain steps by channel as its count's share of gain code 8's for the same light, this unit's AoC registry (payloads/display ambient.rs `GAIN_SHARE`, the same numbers: keys/husky/vault-export-2026-11-24/aoc.reg.3), codes 6 to 11; below code 6 the nominal doubling from code 6's share; leakage, wideband, IR1 and IR2 take clear's column (not in the registry).
const GAIN_SHARE: [[f32; 6]; 4] = [
    [4.03185775961208, 2.01192204106987, 1., 0.493194253562113, 0.239671782885746, 0.112454043815857],
    [4.04075479687336, 2.0144040858996, 1., 0.49237577488601, 0.238467073442303, 0.111048021355829],
    [4.0429883978271, 2.01530710821323, 1., 0.491816334907285, 0.237599908234773, 0.110130416835213],
    [4.03971141006614, 2.0141120183188, 1., 0.492338627586782, 0.238519151575129, 0.111121334215689],
];
/// A channel's count at gain code `g` to code 8 units (version 25: a capture or a sweep field no longer restarts at a code change; in the dark the gain control climbs one channel at a time every 128 integrations, so eight codes never held still for 64 and the owner's first capture ran past a minute, 2026-12-05).
fn to_code8(c: usize, g: u8) -> f32 {
    let col = if c < 4 { c } else { 0 };
    let g = g as usize;
    if (6..=11).contains(&g) {
        GAIN_SHARE[col][g - 6]
    } else {
        GAIN_SHARE[col][0] * libm::exp2f(6. - g as f32)
    }
}

/// The integrations each window sums for one sweep field or patch: 2^5, about a third of a second a window at 91 a second, the windows alternating by FIFO read.
const SWEEP_SPAN: u32 = 1 << 5;

/// One window's sums since the show, each read brought to code 8 units by its own codes (`to_code8`), and the newest read (its codes and settings).
#[derive(Clone, Copy, Default)]
struct Acc {
    from: u32,
    n: u32,
    newest: light::Chip,
    sums: [f32; light::CHIP_CHANNELS],
}
impl Acc {
    /// A read of this window taken: counted when it is new (its counter moved) and wholly after the show, each channel's count times its code's share, so a code change mid-way costs nothing.
    fn take(&mut self, c: &light::Chip, shown: u64) {
        if c.at <= shown || c.total == self.from || c.frames == 0 {
            return;
        }
        self.from = c.total;
        self.n += c.frames;
        self.newest = *c;
        for (k, (s, &v)) in self.sums.iter_mut().zip(&c.sums).enumerate() {
            *s += v as f32 * to_code8(k, c.gains[k]);
        }
    }
}

/// Both windows' blocks read once: the dark window's and the lit window's, or what the mailbox said instead.
fn read_pair(view: &Option<View<S_VIEW>>) -> Result<(light::Chip, light::Chip), &'static str> {
    let mut words = [0u64; light::PAIR_WORDS];
    let got = match view {
        Some(v) => v.read(&mut words),
        None => return Err("no light mailbox (a kernel from before 2026-12-03)"),
    };
    match got {
        Got::Fresh { kind: light::KIND, .. } => match (light::chip(&words), light::lit(&words)) {
            (Some(d), Some(l)) => Ok((d, l)),
            _ => Err("the light mailbox holds no chip blocks (a sensors process from before 2026-12-05)"),
        },
        Got::Dead { .. } => Err("the light mailbox has no writer (the sensors process ended)"),
        Got::Never => Err("nothing published in the light mailbox yet"),
        _ => Err("the light mailbox holds another layout"),
    }
}

impl Sweep {
    pub(crate) fn say(&self, s: &str) {
        ferros_sys::console(self.grants, s.as_bytes());
    }

    /// The box [x0, x1) by [y0, y1) in `code`, the last one gone, shown; its centre once clipped to the glass, None when none of it is on the glass (nothing shown).
    pub(crate) fn show_box(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, code: u64) -> Option<(usize, usize)> {
        if x1 <= 0 || y1 <= 0 || x0 >= self.w as i64 || y0 >= self.h as i64 {
            return None;
        }
        // WHY the bounds: the grid's squares reach past the glass's edges; each is drawn as far as the glass goes, never into another row or past the surface.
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
        self.code = code;
        self.present(changed);
        Some((((x0 + x1) >> 1), ((y0 + y1) >> 1)))
    }

    /// The box `c` presented, the window as `BAKED` codes of the panel's own (`window::PANEL`: the display's present passes them thru untouched since 2026-12-04, when `BAKED` alone became working values).
    pub(crate) fn present(&mut self, c: (usize, usize, usize, usize)) {
        window::show_full(self.display, self.base, 0, 0, self.w as u16, self.h as u16, window::APP, window::BAKED, (c.0 as u16, c.1 as u16, (c.2 - c.0) as u16, (c.3 - c.1) as u16), window::OPAQUE | window::PANEL);
        self.shown_at = ferros_sys::now();
    }

    /// The next `n` fresh raw samples (each with every block as the mailbox held it then), asleep on the bell between publishes; Stopped by a finger, the window going behind, or the mailbox gone.
    pub(crate) fn fresh(&mut self, n: usize) -> Result<Vec<[light::Block; light::BLOCKS]>, Stopped> {
        let mut got = Vec::new();
        let mut pass = !self.stamped;
        loop {
            let seen = BELL.load(Ordering::Acquire);
            if STOP.load(Ordering::Acquire) || BEHIND.load(Ordering::Acquire) {
                return Err(Stopped(true));
            }
            match read_box(&self.view) {
                Ok(b) => {
                    let raw = b[light::RAW];
                    if raw.samples != self.last {
                        self.last = raw.samples;
                        let after = if self.stamped { raw.at >= self.shown_at + settle() } else { !core::mem::replace(&mut pass, false) };
                        if after {
                            got.push(b);
                            if got.len() == n {
                                return Ok(got);
                            }
                        }
                    }
                }
                Err(why) => {
                    self.say(&alloc::format!("cal: {why}\n"));
                    return Err(Stopped(false));
                }
            }
            ferros_sys::wait_world(&BELL, seen, 0);
        }
    }

    /// One line: `head`, the sample's number and stamp, then its floats with `sat` marks.
    fn line(&self, head: &str, b: &light::Block) {
        self.line_with(head, b, "");
    }

    /// `line` with `tail` after the floats.
    fn line_with(&self, head: &str, b: &light::Block, tail: &str) {
        self.say(&block_line(&alloc::format!("cal: sweep {head}"), light::RAW, b, tail));
    }

    /// What is on the glass now read once the AoC's auto gain has settled (version 8: the 2026-12-04 run's red field, read right after white, came out near zero while its gains still moved): fresh samples one at a time until two in a row carry the same gain word (raw float `GAIN_WORD`), those two answered; at `SETTLE_MOST` samples, the last two, and true: the gain never settled.
    /// The sweep's floor and fields and a capture share it.
    fn settle(&mut self) -> Result<([[light::Block; light::BLOCKS]; 2], bool), Stopped> {
        let mut last = self.fresh(1)?.pop().unwrap();
        let mut before = last;
        for _ in 1..SETTLE_MOST {
            let b = self.fresh(1)?.pop().unwrap();
            if b[light::RAW].raw[GAIN_WORD] == last[light::RAW].raw[GAIN_WORD] {
                return Ok(([last, b], false));
            }
            before = core::mem::replace(&mut last, b);
        }
        Ok(([before, last], true))
    }

    /// The field on the glass now read on the chip's own block (version 22; ferros drives the TMD3719 since 2026-12-05, two windows a frame, SENSORS.md): both windows, the dark one and the lit one, each summed over `SWEEP_SPAN` integrations wholly after the show, in code 8 units (version 25), one line a window: `cal: sweep <name> dark|lit A#n integrations codes c0..c7 sums at code 8 clear .. red .. green .. blue .. leakage .. wideband .. ir1 .. ir2 ..`, in the chip's data order.
    /// Answers both windows and both lines, dark first, for the step to be kept (keep.rs).
    fn settled(&mut self, name: &str) -> Result<([Window; 2], [String; 2]), Stopped> {
        let shown = self.shown_at;
        let mut acc = [Acc::default(); 2];
        loop {
            let seen = BELL.load(Ordering::Acquire);
            if STOP.load(Ordering::Acquire) || BEHIND.load(Ordering::Acquire) {
                return Err(Stopped(true));
            }
            let (dark, lit) = match read_pair(&self.view) {
                Ok(p) => p,
                Err(why) => {
                    self.say(&alloc::format!("cal: {why}\n"));
                    return Err(Stopped(false));
                }
            };
            for (a, c) in acc.iter_mut().zip([dark, lit]) {
                a.take(&c, shown);
            }
            if acc.iter().all(|a| a.n >= SWEEP_SPAN) {
                let mut lines = [String::new(), String::new()];
                for ((a, which), line) in acc.iter().zip(["dark", "lit"]).zip(lines.iter_mut()) {
                    *line = alloc::format!("cal: sweep {name} {which} A#{} integrations codes", a.n);
                    for g in a.newest.gains {
                        let _ = write!(line, " A#{g}");
                    }
                    line.push_str(" sums at code 8");
                    for (ch, v) in light::CHIP_NAMES.iter().zip(&a.sums) {
                        let _ = write!(line, " {ch} ");
                        float(line, *v, 6);
                    }
                    line.push('\n');
                    self.say(line);
                }
                let windows = [0, 1].map(|i| Window { integrations: acc[i].n, newest: acc[i].newest, sums: acc[i].sums });
                return Ok((windows, lines));
            }
            ferros_sys::wait_world(&BELL, seen, 0);
        }
    }

    /// The sweep's state for a run: the stamps checked against the counter, the last raw sample taken as seen.
    pub(crate) fn new(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>) -> Sweep {
        let mut sw = Sweep { grants, display, base, w, h, view: *view, stamped: false, lit: None, shown_at: 0, last: 0, at: 0, code: 0 };
        // The AoC's stamps on ferros's counter: the newest raw sample's within the last 2^2 s and not ahead of now by more than a second.
        let now = ferros_sys::now();
        let f = ferros_sys::freq();
        if let Ok(b) = read_box(view) {
            let raw = b[light::RAW];
            sw.last = raw.samples;
            sw.stamped = raw.samples != 0 && raw.at < now + f && raw.at + (f << 2) > now;
        }
        sw
    }

    /// The whole window black, as panel codes.
    pub(crate) fn blank(&mut self) {
        self.lit = None;
        self.code = 0;
        Surf::fill64(window::PORCH, (self.w * self.h) as u64, 0);
        self.present((0, 0, self.w, self.h));
    }
}

/// One console line: `head`, the block's sample number and stamp, then its floats with `sat` marks (block `k`'s full scale), then `tail`.
pub(crate) fn block_line(head: &str, k: usize, b: &light::Block, tail: &str) -> String {
    let mut s = String::new();
    let _ = write!(s, "{head} A#{} aoc A#{}:", b.samples, b.aoc_ns);
    for (i, &f) in b.kept().iter().enumerate() {
        s.push(' ');
        float(&mut s, f, 6);
        if saturated(k, i, b) {
            s.push_str(" sat");
        }
    }
    s.push_str(tail);
    s.push('\n');
    s
}

/// Eagle time now in nanoseconds (Eagle seconds are SI seconds; ferros_sys `eagle_now` counts hydrogen periods).
pub(crate) fn eagle_ns() -> i64 {
    ns(ferros_sys::eagle_now())
}

/// An Eagle time in oscillations as nanoseconds, as the console's lines say it.
fn ns(osc: i64) -> i64 {
    (osc as i128 * 1_000_000_000 / ferros_sys::EAGLE_OSCILLATIONS_PER_SECOND as i128) as i64
}

/// The held fields (version 10, white alone; version 12, the primaries after it; owner, 2026-12-04, the i1 Pro on the glass reading the panel's white and primaries at several brightness stops): the whole window white at the full code, nothing else drawn; each finger landing anywhere in the window moves to the next field, red, green, blue, each alone at the full code, then (version 13) the working white thru the present stage as any app's pixels, and the sixth releases (as does the window going behind). Each field logged as `cal: hold <field>`, the end as `cal: hold released`. The caller draws the working window again after.
pub fn white(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>) {
    let mut sw = Sweep::new(grants, display, base, w, h, view);
    'fields: for (name, code, panel) in [("white", WHITE, true), ("red", PRIMARIES[0].1, true), ("green", PRIMARIES[1].1, true), ("blue", PRIMARIES[2].1, true), ("white working", WORKING_WHITE, false)] {
        STOP.store(false, Ordering::Release);
        if panel {
            sw.show_box(0, 0, w as i64, h as i64, code);
        } else {
            // The working white thru the present stage as any app's pixels (no `PANEL`): what the UI's white becomes at this brightness and mode.
            sw.lit = None;
            Surf::fill64(window::PORCH, (w * h) as u64, code);
            window::show_full(display, base, 0, 0, w as u16, h as u16, window::APP, window::WORKING, (0, 0, w as u16, h as u16), window::OPAQUE);
        }
        sw.say(&alloc::format!("cal: hold {name}\n"));
        loop {
            let seen = BELL.load(Ordering::Acquire);
            if BEHIND.load(Ordering::Acquire) {
                break 'fields;
            }
            if STOP.swap(false, Ordering::AcqRel) {
                continue 'fields;
            }
            ferros_sys::wait_world(&BELL, seen, 0);
        }
    }
    sw.say("cal: hold released\n");
}

/// The chip's block read once (version 21: ferros drives the TMD3719 itself since 2026-12-05 and the AoC's raw report no longer updates): its newest frame, or what the mailbox said instead.
fn read_chip(view: &Option<View<S_VIEW>>) -> Result<light::Chip, &'static str> {
    let mut words = [0u64; light::ALL_WORDS];
    let got = match view {
        Some(v) => v.read(&mut words),
        None => return Err("no light mailbox (a kernel from before 2026-12-03)"),
    };
    match got {
        Got::Fresh { kind: light::KIND, .. } => light::chip(&words).ok_or("the light mailbox holds no chip block (a sensors process from before 2026-12-05)"),
        Got::Dead { .. } => Err("the light mailbox has no writer (the sensors process ended)"),
        Got::Never => Err("nothing published in the light mailbox yet"),
        _ => Err("the light mailbox holds another layout"),
    }
}

/// The integrations a chip capture spans after the blank (the gain codes must hold over the last half of them): 2^6, about 0.7 s at 91 a second.
const CHIP_SPAN: u32 = 1 << 6;

/// Capture `k` on the chip's own block (version 21): the window black, then the chip's frames summed from the first one wholly after the blank until `CHIP_SPAN` integrations have passed, each read in code 8 units by its own codes (version 25), one line: the window (astep, atime, the sync delay), the codes of the newest read, the summed counts of the eight channels in code 8 units and the integrations summed, in the chip's data order (`light::CHIP_NAMES`).
/// Then kept in the hold before `done` (version 26, keep.rs), its copies said: `cal: capture A#k kept, A#c copies`.
pub fn capture_chip(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>, k: u32, keep: &mut Keeper) {
    let mut sw = Sweep::new(grants, display, base, w, h, view);
    sw.blank();
    let shown = sw.shown_at;
    let (mut from, mut n, mut sums, mut codes) = (0u32, 0u32, [0f32; light::CHIP_CHANNELS], [0u8; light::CHIP_CHANNELS]);
    // The driver's FIFO overflow counter at the first read summed (`Chip::lost` counts since the driver started, so a capture's losses are its growth; versions 21 to 26 summed it at every read).
    let mut lost0: Option<u16> = None;
    loop {
        let seen = BELL.load(Ordering::Acquire);
        if STOP.load(Ordering::Acquire) || BEHIND.load(Ordering::Acquire) {
            sw.say(&alloc::format!("cal: capture A#{k} stopped: a finger or the controls\n"));
            return;
        }
        let c = match read_chip(&sw.view) {
            Ok(c) => c,
            Err(why) => {
                sw.say(&alloc::format!("cal: capture A#{k} stopped: {why}\n"));
                return;
            }
        };
        // A frame read after the blank, with its counter past the last one taken; the first after the blank starts the count.
        if c.at > shown && c.total != from && c.frames > 0 {
            // Each read to code 8 units by its own codes (version 25): a code change mid-capture costs nothing, where restarting the sums at each change never let 64 integrations pass while the gain control climbed in the dark.
            from = c.total;
            n += c.frames;
            // WHY wrapping: the driver counts with wrapping_add (payloads/sensors tmd3719.rs), so its growth is the wrapping difference.
            let lost = c.lost.wrapping_sub(*lost0.get_or_insert(c.lost));
            codes = c.gains;
            for (k, (s, &v)) in sums.iter_mut().zip(&c.sums).enumerate() {
                *s += v as f32 * to_code8(k, c.gains[k]);
            }
            if n >= CHIP_SPAN {
                let at = ferros_sys::eagle_now();
                let mut line = alloc::format!("cal: capture A#{k} eagle A#{} chip A#{n} integrations (A#{lost} lost) astep A#{} atime A#{} delay A#{} codes", ns(at), c.astep, c.atime, c.sync_delay);
                for g in codes {
                    let _ = write!(line, " A#{g}");
                }
                line.push_str(" sums at code 8");
                for (name, s) in light::CHIP_NAMES.iter().zip(&sums) {
                    let _ = write!(line, " {name} ");
                    float(&mut line, *s, 6);
                }
                line.push('\n');
                sw.say(&line);
                keep.begin();
                if let Some(copies) = keep.capture(k, at, &Window { integrations: n, newest: c, sums }, &line) {
                    sw.say(&alloc::format!("cal: capture A#{k} kept, A#{copies} copies\n"));
                }
                sw.say(&alloc::format!("cal: capture A#{k} done\n"));
                return;
            }
        }
        ferros_sys::wait_world(&BELL, seen, 0);
    }
}

/// Capture `k` (version 9; owner, 2026-12-04, the illuminant calibration against a Sekonic: RGB panels and tungsten): the whole window black (the meter and the buttons gone, nothing lit), the light box read until the gain settles (`settle`, as the sweep's floor), then two lines each for the raw block, the light block (type 9) and the rear spectral block (type 12, the VD6282, which faces the table), and `cal: capture A#<k> done`. `k` counts from 0 since Cal started, so the owner's Sekonic scans match by order. The caller draws the working window again after.
pub fn capture(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>, k: u32) {
    let mut sw = Sweep::new(grants, display, base, w, h, view);
    sw.blank();
    match sw.settle() {
        Ok((two, unsettled)) => {
            let t = eagle_ns();
            let tail = if unsettled { " (gain unsettled)" } else { "" };
            for (block, name) in [(light::RAW, "raw"), (light::LIGHT, "light"), (light::SPECTRAL, "spectral")] {
                for b in &two {
                    sw.say(&block_line(&alloc::format!("cal: capture A#{k} eagle A#{t} {name}"), block, &b[block], tail));
                }
            }
            sw.say(&alloc::format!("cal: capture A#{k} done\n"));
        }
        Err(Stopped(true)) => sw.say(&alloc::format!("cal: capture A#{k} stopped: a finger or the controls\n")),
        Err(Stopped(false)) => sw.say(&alloc::format!("cal: capture A#{k} stopped\n")),
    }
}

/// The sweep, whole: floor, full fields, grid about the measured centre, done; the caller draws the working window again after.
/// Each step kept in the hold as it is read (version 26, keep.rs): sweep `run` counts from 0 since Cal started, and the end says how many of its steps were kept.
pub fn run(grants: u64, display: u64, base: u64, w: usize, h: usize, view: &Option<View<S_VIEW>>, keep: &mut Keeper, run: u32) {
    let mut sw = Sweep::new(grants, display, base, w, h, view);
    let stop = ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS);
    sw.say(&alloc::format!("cal: sweep brightness pref A#{stop} (stops below the top; 255 unset, the display uses 2)\n"));
    if stop != 0 {
        sw.say("cal: sweep note: brightness is not at the top dot; the leak map is at this stop\n");
    }
    sw.say(if sw.stamped { "cal: sweep: fresh by the AoC's stamps, a sample wholly after its patch's show\n" } else { "cal: sweep: the AoC's stamps are not on the counter here; fresh by count, the first sample after a show passed over\n" });
    // Black, as working values are black too, then the window as panel codes.
    sw.blank();
    keep.begin();
    let end = sweep(&mut sw, keep, run, stop);
    sw.say(&alloc::format!("cal: sweep A#{run} kept A#{} of A#{} steps in the hold\n", keep.kept, keep.tried));
    match end {
        Ok(()) => {}
        Err(Stopped(true)) => sw.say(&alloc::format!("cal: sweep stopped at grid position A#{}: a finger or the controls: hide the controls and the edges before the next run\n", sw.at)),
        Err(Stopped(false)) => sw.say(&alloc::format!("cal: sweep stopped at grid position A#{}\n", sw.at)),
    }
}

/// The step on the glass now read (`settled`) and kept (keep.rs): what was shown, the box lit (the whole glass when none is, the floor), both windows, both lines.
fn step(sw: &mut Sweep, keep: &mut Keeper, run: u32, brightness: u8, name: &str) -> Result<(), Stopped> {
    let (windows, lines) = sw.settled(name)?;
    let (x0, y0, x1, y1) = sw.lit.unwrap_or((0, 0, sw.w, sw.h));
    let shown = Shown { code: sw.code, x0, y0, x1, y1, width: sw.w, height: sw.h };
    keep.sweep(run, keep.tried, name, brightness, &shown, &windows, &lines);
    Ok(())
}

fn sweep(sw: &mut Sweep, keep: &mut Keeper, run: u32, brightness: u8) -> Result<(), Stopped> {
    let (w, h) = (sw.w, sw.h);
    // The floor, once the gain has settled.
    step(sw, keep, run, brightness, "floor")?;
    // The full fields (owner, 2026-12-03): white, then each primary alone, over the whole window, each read once its gain has settled, then black again: each primary's total leak, for the normalisation.
    for (name, code) in [("white", WHITE), ("white-red", PRIMARIES[0].1), ("white-green", PRIMARIES[1].1), ("white-blue", PRIMARIES[2].1)] {
        sw.show_box(0, 0, w as i64, h as i64, code);
        step(sw, keep, run, brightness, name)?;
    }
    sw.lit.take();
    Surf::fill64(window::PORCH, (w * h) as u64, 0);
    sw.present((0, 0, w, h));
    // The sensor's centre, measured (version 7; owner, 2026-12-04: "Shouldn't need to re zebra the whole screen. we know the area of interest."), in this glass's pixels.
    let (cx, cy) = ((CENTRE.0 * w as u64 / CENTRE_ON.0) as i64, (CENTRE.1 * h as u64 / CENTRE_ON.1) as i64);
    sw.say(&alloc::format!("cal: sweep centre x A#{cx} y A#{cy} (measured on the Pro, x A#{} y A#{} of A#{} by A#{})\n", CENTRE.0, CENTRE.1, CENTRE_ON.0, CENTRE_ON.1));
    // The grid (version 6, from the measured run: nothing read above the noise past 84 px from the centre): fine squares on a pitch of their own size over the square `GRID_HALF` squares each side of the centre, each red, then green, then blue alone. No end test: the extent is the measured reach with margin.
    let fine = w >> FINE_LOG;
    let side = GRID_HALF << 1;
    sw.say(&alloc::format!("cal: sweep grid: A#{} positions, A#{} steps\n", side * side, side * side * PRIMARIES.len()));
    let (x0, y0) = (cx - (GRID_HALF * fine) as i64, cy - (GRID_HALF * fine) as i64);
    let mut positions = 0usize;
    for row in 0..side {
        for col in 0..side {
            sw.at = row * side + col;
            let (bx, by) = (x0 + (col * fine) as i64, y0 + (row * fine) as i64);
            let mut on_glass = false;
            for &(name, code) in PRIMARIES.iter() {
                let Some((x, y)) = sw.show_box(bx, by, bx + fine as i64, by + fine as i64, code) else { continue };
                on_glass = true;
                step(sw, keep, run, brightness, &alloc::format!("{name} x A#{x} y A#{y} s A#{fine}"))?;
            }
            if on_glass {
                positions += 1;
            }
        }
    }
    sw.say(&alloc::format!("cal: sweep done: grid A#{positions}\n"));
    Ok(())
}
