//! ferros's own driver for the front light sensor, the TMD3719 under the panel (owner, 2026-12-05: Google's driver off the chip, docs/SENSORS.md "ferros drives the TMD3719").
//! The chip sits on the AoC's i2c0 at G#39, which the AP cannot reach; every register goes thru the AoC's USF I2C server (usf.rs `i2c_transfer`), one write or one write-then-read a request.
//! The register map is the datasheet's (ams OSRAM DS000748): ALS only, all eight channels (clear, red, green, blue, leakage, wideband, IR1, IR2), the gains and the integration ours, the chip's own AGC off.
//! Each integration starts on the panel's VSYNC (the TE2 line the registry's `te2_alignment` names) after SYNC_DELAY, and the chip writes its eight counts into its FIFO; the FIFO is read on the sensors loop's own wakes (the AoC's doorbell), at most every 2^-5 s, so no timer paces it and no integration is lost while the FIFO holds 64 entries (8 integrations, 66 ms at 120 Hz).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use ferros_sys::mailbox::light::{Chip as Frame, CHIP_CHANNELS, CHIP_NAMES};
use ferros_sys::{freq, now};

/// The reads that failed since the start (`read`).
static FAILS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
const BUS: &[u8] = b"i2c0\0";
/// The bus clock the server is asked for: the registry's `bus_freq_hz` and the chip's fastest (DS000748 Figure 11, 400 kHz).
const CLOCK: u32 = 400_000;
const ADDR: u8 = 0x39;

const ENABLE: u8 = 0x80;
const MEAS_MODE0: u8 = 0x81;
#[cfg_attr(not(feature = "tmd3719-sweep"), allow(dead_code))]
const ATIME: u8 = 0x84;
const MOD_GAIN: u8 = 0x89;
const ID: u8 = 0x92;
const SYNC_DELAY: u8 = 0x4F;
const VSYNC_CFG0: u8 = 0x53;
const AZ_CONFIG: u8 = 0xA4;
const STATUS: u8 = 0xB7;
const CONTROL: u8 = 0xF6;
const FIFO_MAP: u8 = 0xF9;
const FIFO_STATUS: u8 = 0xFB;
const FDATA: u8 = 0xFC;
const ADATA: u8 = 0xC0;

const PON: u8 = 1;
const AEN: u8 = 1 << 4;
/// MEAS_MODE0 G#43: ALS diodes on (bit 0), diode set B (bit 1, Google's), CL_APF_VSYNC (bit 6, Google's); the proximity diodes off (bits 3:2).
/// With the proximity diodes on the FIFO also carries IR1 and IR2, eight entries an integration instead of six, but both read 0 under room LEDs and under the owner's tungsten lamp at 4096x (2026-12-05) while wideband read 190 to clear's 115: their routing is not in DS000748, so they stay off and wideband is the infrared term.
const MEAS_ALS: u8 = 1 | 1 << 1 | 1 << 6;
/// MEAS_MODE1: FIFO_MODE 1, 32-bit entries.
const FIFO_32: u8 = 1;
/// The channels an integration writes to the FIFO with the proximity diodes off (`MEAS_ALS`): clear, red, green, blue, leakage, wideband, a bit each.
const WHOLE: u8 = (1 << 6) - 1;
/// TRIGGER_MODE: MOD_TRIGGER_TIMING 5, the modulators started by VSYNC; proximity off.
const TRIG_VSYNC: u8 = 5;
/// VSYNC_CFG0 as Google left it: OSC_CAL_MODE 2, the oscillator calibrated whenever possible (G#10 at power-on).
const VSYNC0: u8 = 0x12;
/// VSYNC_CFG1: VSYNC_FREQ for 120 Hz, 28 Hz + 2 Hz × 46.
const VSYNC_120: u8 = 46;
/// AZ_CONFIG: the ALS counters auto-zeroed every cycle (Google's).
const AZ_EVERY: u8 = 1;
/// CONTROL's FIFO_CLR.
const FIFO_CLR: u8 = 1 << 1;

/// The production window (2026-12-05, the sweeps with TE2 fixed, docs/SENSORS.md "ferros drives the TMD3719" step 5): the panel's slot after TE2's rise reads the black floor, a 0.1 ms window starting anywhere from 260 to 455 µs at brightness 62 (high brightness mode) and from 325 to 455 µs at the floor, so dark from 325 to 555 µs in both.
/// The window sits in that with 40 µs either side: 135 cycles (366 µs) after the edge, ATIME 0 and ASTEP 54 (55 × 2.7127 µs = 149 µs), ending at 515 µs.
/// Earlier windows: 1420 cycles with ASTEP 140 (3852 µs, 382 µs: the smeared mid-frame dip while TE2 was changeable), and Google's ASTEP 588 (1.6 ms) at 124 cycles (the registry's `sync_delay_ns` 338136), across the slot and the lit frame after it.
pub const START: Window = Window { atime: 0, astep: 54, sync_delay: 135 };
/// The lit window (owner and coordinator, 2026-12-05: a highlight near the sensor adds three to four stops of panel light, and at 2 % of it in the dark window no leak model is good enough, so the panel is measured): the same length, 737 cycles (2000 µs) after TE2's rise, on the plateau well clear of both slots (260 to 555 µs and 4427 to 4557 µs).
pub const LIT_WINDOW: Window = Window { atime: 0, astep: 54, sync_delay: 737 };
/// The lit window's starting codes: 4 (32x) for the colour, leakage and wideband channels (the panel's white at its top code reads about 220 an integration at code 8 in this length, so about 14 at code 4); IR1 and IR2 11 as in the dark window. The gain control runs per window from there.
pub const LIT_GAINS: [u8; CHIP_CHANNELS] = [4, 4, 4, 4, 4, 4, 11, 11];
/// The share of the panel's light the dark window still sees (2026-12-05, step 5: 4.4 counts of a lit 220 at code 8, about 2 %): 2^-6, provisional until the owner's dark-room sweep measures it (docs/SENSORS.md step 7).
pub const DARK_SHARE: f32 = 1. / (1 << 6) as f32;
/// The starting gains, MOD_GAIN codes by channel, which the gain control (`steer`) moves from there: colour, leakage and wideband 10 (2048x), which puts clear near 50 counts in this window at about 20 lux (an estimate from Google's lux beside ferros's counts, no meter: docs/SENSORS.md); IR1 and IR2 11, unmeasured (not in the FIFO with the proximity diodes off).
/// MOD_GAIN's top code, 4096x (12 to 15 reserved).
const GAIN_TOP: u8 = 11;
pub const GAINS: [u8; CHIP_CHANNELS] = [10, 10, 10, 10, 10, 10, 11, 11];

/// The FIFO read at most this often, on the loop's wakes: a 2^5th of a second, four frames at 120 Hz, half the FIFO.
const READ_EVERY_LOG2: u32 = 5;
/// Raw FIFO reads put on the console after a start, to read the entries' format off the device.
const RAW_SAID: u32 = 1 << 2;
/// Switches said on the console after a start (`switch`), with the next batch's clear count by integration.
const SWITCH_SAID: u32 = 1 << 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Window {
    pub atime: u8,
    pub astep: u16,
    pub sync_delay: u16,
}

/// One window's own state: its timing, its gain codes and its gain control's memory.
#[derive(Clone, Copy)]
pub struct Side {
    pub window: Window,
    pub gains: [u8; CHIP_CHANNELS],
    /// Integrations counted for this window since the driver started.
    total: u32,
    /// Whether IR1 and IR2 have read anything yet: until they do they stay at code 11 and out of the gain control.
    ir_seen: bool,
    /// Per channel, integrations in a row under an eighth of full scale (`steer`'s retry upward).
    quiet: [u32; CHIP_CHANNELS],
    /// Per channel, the quiet run a retry waits for, as a log2: `RETRY_FIRST_LOG2`, doubled each time a retry is stepped straight back down.
    wait_log2: [u8; CHIP_CHANNELS],
    /// Per channel, whether the last change was a retry, so the next read can tell whether it held.
    retried: [bool; CHIP_CHANNELS],
    /// Per channel, reads in a row over three quarters of full scale: the code steps down at the second.
    over: [u8; CHIP_CHANNELS],
    /// Per channel, whether the last change was a step down: until a retry holds, only the retry (its wait) steps the code up again, not the sixty-fourth.
    downed: [bool; CHIP_CHANNELS],
}

impl Side {
    pub const fn new(window: Window, gains: [u8; CHIP_CHANNELS]) -> Side {
        Side { window, gains, total: 0, ir_seen: false, quiet: [0; CHIP_CHANNELS], wait_log2: [RETRY_FIRST_LOG2; CHIP_CHANNELS], retried: [false; CHIP_CHANNELS], over: [0; CHIP_CHANNELS], downed: [false; CHIP_CHANNELS] }
    }
}

pub struct Tmd3719 {
    server: u32,
    /// The window the chip integrates now.
    pub side: Side,
    /// The other window, programmed at the next switch (`pair`).
    other: Side,
    /// Which window `side` is: `DARK` or `LIT`.
    pub which: u8,
    /// Whether the two windows alternate (owner and coordinator, 2026-12-05: measure the panel instead of modelling it); off for the sweep, which holds one window.
    pub pair: bool,
    last_read: u64,
    lost: u16,
    raw_said: u32,
    /// Reads in a row without a frame (`poll`).
    empty: u32,
    /// A write of the last programming failed, or the chip was found with the ALS off: `poll` programs the window again.
    unstarted: bool,
    /// Programmings repeated so far (`unstarted`), said at each power of two.
    restarts: u32,
    /// Switches said on the console with their cost and the batch after them, to read off the device whether the chip takes a new window for the next integration.
    switch_said: u32,
    /// Whether ferros's gain control runs (`steer`): off for the sweep, which holds its own gains.
    pub auto: bool,
    /// The ALS just started again (a gain change or a switch): its first integration is dropped, neither published nor steered by; 0 none, 1 before that integration's first entry, 2 inside it.
    dropping: u8,
    /// The integration the FIFO is part way thru writing: the channels seen so far (a bit each) and their counts, kept across reads and emptied with the FIFO (`program`).
    /// Measured 2026-12-08 on the Pro's kept log: 69 of 609 published reads had counted an integration at its clear entry while its later entries were not in the FIFO yet (one integration read: blue and wideband 0, 31 times red and green 0 too; two read: blue and wideband at half; three: at two thirds), so the room's white dipped for a read.
    part: (u8, [u32; CHIP_CHANNELS]),
}

/// The dark window: in the panel's slot after TE2's rise.
pub const DARK: u8 = 0;
/// The lit window: on the panel's plateau.
pub const LIT: u8 = 1;

/// The retry upward's first wait: 2^7 integrations in a row under an eighth of full scale, about 1.4 s at the panel's 91 a second, the display's own estimate span.
const RETRY_FIRST_LOG2: u8 = 7;
/// Its longest wait, 2^9 integrations, about 5.6 s: WHY a last span, the wait doubles at each retry stepped back down, and a channel that met the panel's white would otherwise wait longer at each meeting, climbing back only that long after the light left (2^12 measured 2026-12-05: red, green and blue stayed two codes low for 16 s after the white went black); at 2^9, under a white that stays, a retry and its step back come once every 5.6 s.
const RETRY_LAST_LOG2: u8 = 9;

fn hex(b: &[u8]) -> String {
    let mut s = String::new();
    for (i, x) in b.iter().enumerate() {
        let _ = write!(s, "{}{x:02X}", if i == 0 { "" } else { " " });
    }
    s
}

impl Tmd3719 {
    /// One write of `bytes` starting at register `reg` (the chip's pointer auto-increments, DS000748 "I²C Protocol"): the server's status, or u32::MAX with no reply.
    fn write(&self, reg: u8, bytes: &[u8]) -> u32 {
        let mut w = Vec::with_capacity(1 + bytes.len());
        w.push(reg);
        w.extend_from_slice(bytes);
        crate::usf::i2c_transfer(self.server, BUS, CLOCK, ADDR, &w, 0).map(|r| r.0).unwrap_or(u32::MAX)
    }

    /// `n` registers from `reg`: None when the server refused or did not answer, or answered short.
    /// A failure is counted, and said on the console at the first and at each power of two after.
    fn read(&self, reg: u8, n: u32) -> Option<Vec<u8>> {
        let r = crate::usf::i2c_transfer(self.server, BUS, CLOCK, ADDR, &[reg], n);
        match r {
            Some((0, d, _)) if d.len() == n as usize => Some(d),
            _ => {
                let k = FAILS.fetch_add(1, core::sync::atomic::Ordering::Relaxed) + 1;
                if k & (k - 1) == 0 {
                    crate::say(&alloc::format!("tmd3719: read G#{reg:02X} A#{n} failed (A#{k} so far): {:?}\n", r.map(|(st, d, len)| (st, d.len(), len))));
                }
                None
            }
        }
    }

    /// Find the server, check the chip's ID, and start ferros's ALS with `window` and `gains`; the settings read back on the console.
    pub fn start(window: Window, gains: [u8; CHIP_CHANNELS], out: &mut String) -> Option<Tmd3719> {
        let Some(server) = crate::usf::server(&crate::usf::I2C_BUS) else {
            out.push_str("tmd3719: the AoC's I2C server did not answer Get server: no light sensor\n");
            return None;
        };
        let mut t = Tmd3719 { server, side: Side::new(window, gains), other: Side::new(LIT_WINDOW, LIT_GAINS), which: DARK, pair: true, last_read: 0, lost: 0, raw_said: 0, empty: 0, unstarted: false, restarts: 0, switch_said: 0, auto: true, dropping: 0, part: (0, [0; CHIP_CHANNELS]) };
        match t.read(ID, 1) {
            Some(id) if id[0] == 0x40 => {}
            r => {
                let _ = writeln!(out, "tmd3719: ID read {:?}, not the TMD3719's G#40: left alone", r);
                return None;
            }
        }
        let st = t.configure();
        let _ = writeln!(out, "tmd3719: ferros's ALS started (the writes' statuses {st:?}); {}", t.readback());
        Some(t)
    }

    /// The configuration in the datasheet's order (DS000748 "Power, Enable, and Operation"): everything off, every field set, PON, then AEN; the FIFO cleared before the ALS starts. The servers' statuses, in order.
    fn configure(&mut self) -> [u32; 8] {
        let w = self.side.window;
        let g = self.side.gains;
        let pair = |a: u8, b: u8| a & 15 | (b & 15) << 4;
        [
            self.write(ENABLE, &[0]),
            self.write(SYNC_DELAY, &[w.sync_delay as u8, (w.sync_delay >> 8) as u8 & 0x7F]),
            self.write(VSYNC_CFG0, &[VSYNC0, VSYNC_120]),
            // MEAS_MODE0 to AGC_ENABLE in one burst: MEAS_MODE0, MEAS_MODE1, TRIGGER_MODE, ATIME, ASTEP low and high, PTIME, WTIME, the four MOD_GAIN pairs, AGC_ENABLE 0.
            self.write(MEAS_MODE0, &[MEAS_ALS, FIFO_32, TRIG_VSYNC, w.atime, w.astep as u8, (w.astep >> 8) as u8, 0, 0, pair(g[0], g[1]), pair(g[2], g[3]), pair(g[4], g[5]), pair(g[6], g[7]), 0]),
            self.write(AZ_CONFIG, &[AZ_EVERY]),
            self.write(FIFO_MAP, &[0xFF, 0]),
            self.write(CONTROL, &[FIFO_CLR]),
            self.write(ENABLE, &[PON | AEN]),
        ]
    }

    /// The chip's settings as it reads them back, one line: ENABLE to AGC_ENABLE, the sync block, the status block.
    fn readback(&self) -> String {
        let a = self.read(ENABLE, 14);
        let s = self.read(SYNC_DELAY, 8);
        let st = self.read(STATUS, 9);
        alloc::format!("G#80: [{}], G#4F: [{}], G#B7: [{}]", a.as_deref().map(hex).unwrap_or_default(), s.as_deref().map(hex).unwrap_or_default(), st.as_deref().map(hex).unwrap_or_default())
    }

    /// New gains (MOD_GAIN codes by channel) for the window the chip runs now, programmed whole (`program`). The servers' statuses, in order.
    pub fn set_gains(&mut self, g: [u8; CHIP_CHANNELS]) -> [u32; 6] {
        self.side.gains = g;
        self.program()
    }

    /// A new window (its timing and delay) for the window the chip runs now, programmed whole (`program`). The servers' statuses, in order.
    #[cfg_attr(not(feature = "tmd3719-sweep"), allow(dead_code))]
    pub fn set_window(&mut self, w: Window) -> [u32; 6] {
        self.side.window = w;
        self.program()
    }

    /// The window the chip runs now written whole and the ALS started: ENABLE to PON alone, SYNC_DELAY, ATIME and ASTEP, the four MOD_GAIN pairs, a FIFO clear, ENABLE to PON and AEN; the first integration after it dropped. The servers' statuses, in order.
    /// Every write is a transfer of its own thru the AoC's I2C server, and one can fail; a failed one marks the chip `unstarted`, and `poll` programs it again on its next turn.
    /// Measured 2026-12-05 (t22315191): after a gain change the chip read ENABLE G#01, the ALS left off, and never integrated again until the process was restarted, 16384 reads without a frame; the statuses were never looked at, and a window with its drop pending never switched, so nothing wrote ENABLE again.
    fn program(&mut self) -> [u32; 6] {
        let w = self.side.window;
        let g = self.side.gains;
        let pair = |a: u8, b: u8| a & 15 | (b & 15) << 4;
        let st = [
            self.write(ENABLE, &[PON]),
            self.write(SYNC_DELAY, &[w.sync_delay as u8, (w.sync_delay >> 8) as u8 & 0x7F]),
            self.write(ATIME, &[w.atime, w.astep as u8, (w.astep >> 8) as u8]),
            self.write(MOD_GAIN, &[pair(g[0], g[1]), pair(g[2], g[3]), pair(g[4], g[5]), pair(g[6], g[7])]),
            self.write(CONTROL, &[FIFO_CLR]),
            self.write(ENABLE, &[PON | AEN]),
        ];
        self.dropping = 1;
        self.part = (0, [0; CHIP_CHANNELS]);
        self.unstarted = st.iter().any(|&x| x != 0);
        st
    }

    /// On a loop wake: when 2^-5 s has passed since the last read, the FIFO's integrations read and summed, then (pairing) the other window programmed, so the two alternate a read at a time, three or four frames each.
    /// Which window the frame is and the frame, or None (too soon, nothing yet, or the server failed).
    /// Alternating every frame is not reachable from here: the sensors process cannot see a frame start (the chip's interrupt is the AoC's) and each switch is five I2C transfers thru the AoC; so the windows take turns a FIFO read at a time, and the first integration after each switch is dropped.
    pub fn poll(&mut self, out: &mut String) -> Option<(u8, Frame)> {
        let t = now();
        if t.wrapping_sub(self.last_read) < freq() >> READ_EVERY_LOG2 {
            return None;
        }
        if self.unstarted {
            let st = self.program();
            self.restarts += 1;
            if self.restarts & (self.restarts - 1) == 0 {
                let _ = writeln!(out, "tmd3719: the {} window programmed again (A#{} so far): statuses {st:?}", if self.which == DARK { "dark" } else { "lit" }, self.restarts);
            }
            return None;
        }
        let f = self.read_fifo(out).map(|f| (self.which, f));
        // Reads in a row that gave no frame: every 2^5 (about a second) ENABLE is read, and an ALS found off is programmed again; said at each power of two with the chip's state.
        if f.is_none() {
            self.empty += 1;
            if self.empty & ((1 << 5) - 1) == 0 {
                let e = self.read(ENABLE, 14);
                if e.as_ref().is_some_and(|e| e[0] & AEN == 0) {
                    self.unstarted = true;
                }
                if self.empty & (self.empty - 1) == 0 {
                    let st = self.read(STATUS, 9);
                    let fs = self.read(FIFO_STATUS, 1);
                    let _ = writeln!(out, "tmd3719: A#{} reads without a frame: the {} window, dropping A#{}, FIFO_STATUS {:?}, G#80 {:?}, G#B7 {:?}", self.empty, if self.which == DARK { "dark" } else { "lit" }, self.dropping, fs, e, st);
                }
            }
        } else {
            self.empty = 0;
        }
        if self.pair && (f.is_some() || self.dropping == 0) {
            self.switch(out);
        }
        f
    }

    /// The other window programmed and started: the ALS stopped, its delay, its codes and a FIFO clear written, the ALS started, its first integration to be dropped.
    fn switch(&mut self, out: &mut String) {
        core::mem::swap(&mut self.side, &mut self.other);
        self.which ^= 1;
        let t0 = now();
        let w = self.side.window;
        let st = self.program();
        if self.switch_said < SWITCH_SAID {
            self.switch_said += 1;
            let _ = writeln!(out, "tmd3719: switch to the {} window (delay A#{}) took A#{} us, statuses {st:?}", if self.which == DARK { "dark" } else { "lit" }, w.sync_delay, ferros_sys::us_since(t0));
        }
    }

    /// The FIFO read now, whatever the time: its integrations summed, or None (empty, or the server failed).
    pub fn read_fifo(&mut self, out: &mut String) -> Option<Frame> {
        let t = now();
        self.last_read = t;
        let st = self.read(FIFO_STATUS, 1)?[0];
        let level = (st & 0x7F) as usize;
        if st & 0x80 != 0 {
            self.lost = self.lost.wrapping_add(1);
        }
        if level == 0 {
            if self.raw_said < RAW_SAID {
                let _ = writeln!(out, "tmd3719: FIFO_STATUS G#{st:02X}: empty");
            }
            return None;
        }
        let d = self.read(FDATA, (level * 4) as u32)?;
        // An entry is four bytes: the count in the low three, little-endian as ADATA reads, and a tag, 8 × channel, plus 4 under diode set B (measured on the Pro, 2026-12-05: G#00, G#08, ... G#38 under set A), so each entry is summed into its own channel whatever entry a read starts on.
        // An integration is counted when all of its channels (`WHOLE`) are in, in whatever order the chip writes them; one the read caught part way stays in `part` for the next read, and one cut off by a new clear entry is dropped.
        let mut sums = [0u32; CHIP_CHANNELS];
        let mut peak = [0u32; CHIP_CHANNELS];
        let mut frames = 0usize;
        // After a restart the FIFO's first integration is dropped: measured 2026-12-05, the first integration after AEN read G#FF_FFFF or a lit count where the windows after it read the dip's, and the gain control stepped on it and back at once (11 to 9 to 11 on blue under the shell).
        let mut clears = Vec::new();
        for e in d.chunks_exact(4) {
            let c = (e[3] >> 3) as usize & (CHIP_CHANNELS - 1);
            if c == 0 {
                clears.push(e[0] as u32 | (e[1] as u32) << 8 | (e[2] as u32) << 16);
            }
            // `dropping`: 1 waits for the dropped integration's ADATA0, 2 is inside it until the next ADATA0, which is kept.
            match (self.dropping, c == 0) {
                (0, _) => {}
                (1, true) => {
                    self.dropping = 2;
                    continue;
                }
                (2, true) => self.dropping = 0,
                _ => continue,
            }
            if c == 0 {
                self.part.0 = 0;
            }
            self.part.0 |= 1 << c;
            self.part.1[c] = e[0] as u32 | (e[1] as u32) << 8 | (e[2] as u32) << 16;
            if self.part.0 == WHOLE {
                for c in 0..CHIP_CHANNELS {
                    sums[c] = sums[c].wrapping_add(self.part.1[c]);
                    peak[c] = peak[c].max(self.part.1[c]);
                }
                self.part = (0, [0; CHIP_CHANNELS]);
                frames += 1;
            }
        }
        if self.raw_said < RAW_SAID {
            self.raw_said += 1;
            let a = self.read(ADATA, 25);
            let _ = writeln!(out, "tmd3719: FIFO_STATUS G#{st:02X}, A#{frames} integrations: [{}]; ADATA now [{}]", hex(&d), a.as_deref().map(hex).unwrap_or_default());
        }
        if self.pair && self.switch_said > 0 && self.switch_said <= SWITCH_SAID && self.raw_said < RAW_SAID + SWITCH_SAID {
            self.raw_said += 1;
            let _ = writeln!(out, "tmd3719: the {} window's batch, clear by integration (the first dropped): {:?} at codes {:?}", if self.which == DARK { "dark" } else { "lit" }, clears, self.side.gains);
        }
        if frames == 0 {
            return None;
        }
        self.side.total = self.side.total.wrapping_add(frames as u32);
        // The frame carries the codes its integrations were taken at; a change `steer` makes applies to the integrations after it (the FIFO cleared with it).
        let frame = Frame { total: self.side.total, frames: frames as u32, at: t, astep: self.side.window.astep, atime: self.side.window.atime, sync_delay: self.side.window.sync_delay, lost: self.lost, gains: self.side.gains, sums };
        if self.auto {
            self.steer(&peak, frames as u32, out);
        }
        Some(frame)
    }

    /// The count at which an integration of this window is full (measured 2026-12-05: green and blue stopped at 444 under the panel's white with ASTEP 110, 4 × 111; at ASTEP 588 the clear read 1400, past the 589 the datasheet's CFG10 calls full scale), so 4 × (ATIME + 1) × (ASTEP + 1): 220 for the production window.
    /// A channel past its analog range reads G#FF_FFFF, the 24-bit word's top (clear and red under the same white at 2048x), which is above any full scale.
    pub fn full_scale(&self) -> u32 {
        4 * (self.side.window.atime as u32 + 1) * (self.side.window.astep as u32 + 1)
    }

    /// ferros's gain control (coordinator, 2026-12-05; the chip's own AGC stays off): per channel, from the largest count any integration of this read gave, the code down by two when it is above three quarters of full scale on two reads in a row, up by two when it is under a sixty-fourth, one change a read at most, so at most one an integration.
    /// A step rule on a register, not a curve: the code is the chip's MOD_GAIN field and moves in whole codes, each a doubling, and the published codes tell a reader what each sum was taken at; nothing drawn follows the code itself.
    /// The up threshold was a sixteenth at first and the codes oscillated under the panel's own white in high brightness mode (2026-12-05): clear read 544 at code 8 and 20 at code 6, green 564 at 10 and 24 at 8, far more than the fourfold the two codes are, because the window's edges catch the lit panel and the analog front end saturates on that peak, which the integrated count does not scale with; so a channel stepped down at three quarters is stepped up only once it reads under a sixty-fourth, a 48-fold gap against the 4-fold step.
    /// The retry upward (coordinator, 2026-12-05: after bright light clear sat at code 6 reading about 15 in the room, never under the sixty-fourth): a channel whose count stayed under an eighth of full scale for `RETRY_FIRST_LOG2` integrations in a row steps up two codes, one such step a wait.
    /// It cannot meet the down rule on a light that is steady and linear: under an eighth times four is under a half, and the down rule fires at three quarters (the coordinator proposed a quarter, but a quarter times four is the whole scale, past three quarters, so a quarter would step straight back down).
    /// The panel's own white is not linear (its peak saturates the front end at a count far under full scale), so a retry under it can be stepped straight back down; each such retry doubles the channel's next wait, up to `RETRY_LAST_LOG2`, and one that holds sets it back to the first.
    /// IR1 and IR2 stay at code 11 until either reads anything.
    fn steer(&mut self, peak: &[u32; CHIP_CHANNELS], frames: u32, out: &mut String) {
        if peak[6] | peak[7] != 0 {
            self.side.ir_seen = true;
        }
        let full = self.full_scale();
        let mut g = self.side.gains;
        for c in 0..CHIP_CHANNELS {
            if c >= 6 && !self.side.ir_seen {
                continue;
            }
            let was = g[c];
            // The quiet run: integrations in a row whose count stayed under an eighth of full scale, not counted at the top code, where there is nothing to retry, so it never runs past the longest wait and a read's frames.
            if peak[c] < full >> 3 && was < GAIN_TOP {
                self.side.quiet[c] += frames;
            } else {
                self.side.quiet[c] = 0;
            }
            // WHY the two bounds: MOD_GAIN's field holds codes 0 (2x) to 11 (4096x), 12 to 15 reserved (DS000748 Figure 46): there is no code past either end to write, so at an end the channel stays (saturated at 0, near no count at 11) rather than a value being clipped.
            let retry = self.side.quiet[c] >> self.side.wait_log2[c] != 0;
            // WHY two reads in a row: one over-range integration in a read is the dark window catching lit panel on a stray frame (the panel's phase against TE2 slips now and then, step 5), not the room; stepping down on it cost the dark window two codes and its resolution (2026-12-05: clear at code 8 moved in steps of 4 against a room of 12), so a channel steps down only when the next read is over range too.
            let over = peak[c] > full - (full >> 2);
            self.side.over[c] = if over { self.side.over[c] + 1 } else { 0 };
            // One read over range: held, the next read decides (a retry's outcome with it).
            let held = over && self.side.over[c] < 2;
            if held {
            } else if over {
                self.side.over[c] = 0;
                self.side.downed[c] = true;
                g[c] = was.saturating_sub(2);
                // A retry that the next read stepped back down: the light that pushed the code down is still there (the panel's own white in high brightness mode does it, its peak saturating the front end at a count far under full scale), so the next retry waits twice as long.
                if self.side.retried[c] {
                    self.side.wait_log2[c] = (self.side.wait_log2[c] + 1).min(RETRY_LAST_LOG2);
                }
            // WHY the sixty-fourth only when the last change was not a step down: under the panel's white the dark window's blue stepped 11 to 9 on two reads with stray lit integrations, read 0 on the next and stepped straight back up at the sixty-fourth, over and over (2026-12-05, the band over the sensor); after a step down the retry's wait decides.
            } else if (peak[c] < full >> 6 && !self.side.downed[c]) || retry {
                g[c] = (was + 2).min(GAIN_TOP);
                self.side.quiet[c] = 0;
            } else if self.side.retried[c] {
                // A retry that held: the next one waits the first span again, and the sixty-fourth may step the code up again.
                self.side.wait_log2[c] = RETRY_FIRST_LOG2;
                self.side.downed[c] = false;
            }
            if !held {
                self.side.retried[c] = retry && g[c] > was;
            }
            if g[c] != was {
                let _ = writeln!(out, "tmd3719: gain {} code A#{was} to A#{} at count A#{}{}", CHIP_NAMES[c], g[c], peak[c], if self.side.retried[c] { " (retry)" } else { "" });
            }
        }
        if g != self.side.gains {
            if self.pair {
                // The codes go to the chip with this window's next turn (`switch`).
                self.side.gains = g;
            } else {
                self.set_gains(g);
            }
        }
    }
}

/// One console line for a frame: its settings and its sums by channel.
pub fn line(f: &Frame) -> String {
    let mut s = alloc::format!("tmd3719: A#{} integrations (A#{} so far, A#{} lost) atime A#{} astep A#{} delay A#{}:", f.frames, f.total, f.lost, f.atime, f.astep, f.sync_delay);
    for c in 0..CHIP_CHANNELS {
        let _ = write!(s, " {} A#{} (code A#{})", CHIP_NAMES[c], f.sums[c], f.gains[c]);
    }
    s.push('\n');
    s
}

/// The blank sweep (owner, 2026-12-05; development, the feature `tmd3719-sweep`): a window moved thru the panel's frame from the VSYNC edge, 16 integrations summed at each step, the clear count per integration on the console, so the panel's dark slot shows as the minimum.
/// Paced by the I2C server's replies (the FIFO read again as soon as the last read answers), not by a timer; a step gives up after 2^12 reads.
/// The settings the run found (the brightness and white preferences) are said first, so they can be put back.
/// The coarse sweep (2026-12-05, 07c2ebab): a 0.3 ms window (ASTEP 110) from 0 in 32 steps of 96 cycles at gain code 6; it found two dark slots, at 3.9 and 8.1 ms, narrower than its window.
/// The fine sweep: a 0.1 ms window (ATIME 0, ASTEP 36: 37 × 2.7127 µs = 100 µs, whose analog full scale is 4 × 37 = 148 counts) in steps of 24 cycles (65 µs).
/// Since the emission duty runs (DISPLAY-CALIB.md "Emission duty, 2026-12-05"): across the whole frame from the VSYNC edge, 2^8 steps (0 to 16578 µs, a 60 Hz frame; 2026-12-05 the rate runs), so every slot and its shape are in one sweep.
/// The gain is measured, not guessed (the floor run of 2026-12-05 at a code from the brightness put the plateau at 127 of the window's 148, near the analog limit): from code 7 (256x) at a lit delay (2 ms after the edge, lit in every state swept), one code up while twice the clear count per integration stays at or under 96, so the plateau lands between 48 and 96 (`sweep_gain`).
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_GAIN: u8 = 7;
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_ASTEP: u16 = 36;
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_FROM: u16 = 0;
/// The probe's delay, 737 cycles (2000 µs after the VSYNC edge).
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_PROBE: u16 = 737;
/// 2^4 integrations summed at each step and at each probe.
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_WANT: u32 = 1 << 4;

/// The clear count per integration at window `w` and the sums by channel, `SWEEP_WANT` integrations summed; 0 when none came in 2^12 reads.
#[cfg(feature = "tmd3719-sweep")]
fn sweep_step(t: &mut Tmd3719, w: Window) -> (u32, [u32; CHIP_CHANNELS], u32, u32, [u32; 6]) {
    let st = t.set_window(w);
    let (mut frames, mut sums, mut reads) = (0u32, [0u32; CHIP_CHANNELS], 0u32);
    while frames < SWEEP_WANT && reads < 1 << 12 {
        reads += 1;
        if let Some(f) = t.read_fifo(&mut String::new()) {
            frames += f.frames;
            for c in 0..CHIP_CHANNELS {
                sums[c] = sums[c].wrapping_add(f.sums[c]);
            }
        }
    }
    (frames, sums, reads, if frames == 0 { 0 } else { sums[0] / frames }, st)
}

/// The sweep's gain code: up from `SWEEP_GAIN` while the probe's clear count would stay at or under 96 at the next code.
#[cfg(feature = "tmd3719-sweep")]
fn sweep_gain(t: &mut Tmd3719, out: &mut String) -> u8 {
    let mut g = SWEEP_GAIN;
    loop {
        t.set_gains([g; CHIP_CHANNELS]);
        let (_, _, _, clear, _) = sweep_step(t, Window { atime: 0, astep: SWEEP_ASTEP, sync_delay: SWEEP_PROBE });
        let _ = writeln!(out, "tmd3719: blank sweep probe: code A#{g} clear A#{clear} at A#2000 us");
        // WHY the bound: MOD_GAIN's top code is 11 (12 to 15 reserved).
        if clear * 2 > 96 || g >= GAIN_TOP {
            return g;
        }
        g += 1;
    }
}

#[cfg(feature = "tmd3719-sweep")]
pub fn sweep(t: &mut Tmd3719, out: &mut String) {
    t.auto = false;
    t.pair = false;
    let code = sweep_gain(t, out);
    let g = t.set_gains([code; CHIP_CHANNELS]);
    let _ = writeln!(out, "tmd3719: blank sweep: brightness preference A#{}, white preference A#{}, every gain code A#{code}, ASTEP A#{SWEEP_ASTEP} (writes {g:?})", ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS), ferros_sys::pref(ferros_sys::PREF_WHITE));
    const STEPS: u16 = 1 << 8;
    const STEP: u16 = 24;
    for k in 0..STEPS {
        let (frames, sums, reads, clear, st) = sweep_step(t, Window { atime: 0, astep: SWEEP_ASTEP, sync_delay: SWEEP_FROM + k * STEP });
        let sat = t.read(ADATA, 1).map(|a| a[0]).unwrap_or(0xFF);
        let us = (SWEEP_FROM + k * STEP) as u32 * 27127 / 10000;
        let per = |c: usize| if frames == 0 { 0 } else { sums[c] / frames };
        let _ = writeln!(out, "tmd3719: blank sweep delay A#{us} clear A#{clear} (summed A#{}, A#{frames} integrations in A#{reads} reads, ASTATUS G#{sat:02X}, writes {st:?}; per integration red A#{} green A#{} blue A#{} leakage A#{} wideband A#{} ir1 A#{} ir2 A#{})", sums[0], per(1), per(2), per(3), per(4), per(5), per(6), per(7));
    }
}

/// A summary line every 2^4 s (2026-12-05; once a second for the tungsten test, which IR1 and IR2 failed): the period's integrations and wideband, clear and leakage summed over them, wideband less clear being the infrared estimate.
pub struct IrSecond {
    from: u64,
    frames: u32,
    sums: [u32; CHIP_CHANNELS],
}

impl IrSecond {
    pub const fn new() -> IrSecond {
        IrSecond { from: 0, frames: 0, sums: [0; CHIP_CHANNELS] }
    }

    /// A frame added; the line when a second has gathered.
    pub fn add(&mut self, f: &Frame) -> Option<String> {
        if self.from == 0 {
            self.from = f.at;
        }
        self.frames += f.frames;
        for c in 0..CHIP_CHANNELS {
            self.sums[c] = self.sums[c].wrapping_add(f.sums[c]);
        }
        if f.at.wrapping_sub(self.from) < freq() << 4 {
            return None;
        }
        let s = &self.sums;
        let line = alloc::format!("tmd3719: ir A#{} integrations: wideband A#{} (code A#{}) clear A#{} (code A#{}) leakage A#{} (code A#{})\n", self.frames, s[5], f.gains[5], s[0], f.gains[0], s[4], f.gains[4]);
        *self = IrSecond { from: f.at, frames: 0, sums: [0; CHIP_CHANNELS] };
        Some(line)
    }
}

/// The pair solved, per channel, in counts per integration at code 8 (512x): `panel` the panel's own light at the sensor, `room` the room's; NaN for a channel either window had saturated (a mean past the window's full scale) or not read yet.
/// lit = room + panel and dark = room + share × panel, so panel = (lit − dark) / (1 − share) and room = dark − share × panel.
/// A code k is 2^(k + 1) times unity, so a count at code k is brought to code 8 by 2^(8 − k): nominal doublings (the registry's own per-unit shares differ by up to a twentieth, `<channel>_gain<n>_ratio`).
pub fn solve(dark: &Frame, lit: &Frame) -> ([f32; CHIP_CHANNELS], [f32; CHIP_CHANNELS]) {
    let at8 = |f: &Frame, c: usize| -> f32 {
        let full = 4 * (f.atime as u32 + 1) * (f.astep as u32 + 1);
        if f.frames == 0 || f.sums[c] > full * f.frames {
            return f32::NAN;
        }
        let k = 8 - f.gains[c] as i32;
        let scale = if k >= 0 { (1u32 << k) as f32 } else { 1. / (1u32 << -k) as f32 };
        f.sums[c] as f32 / f.frames as f32 * scale
    };
    let mut room = [f32::NAN; CHIP_CHANNELS];
    let mut panel = [f32::NAN; CHIP_CHANNELS];
    for c in 0..CHIP_CHANNELS {
        let (d, l) = (at8(dark, c), at8(lit, c));
        panel[c] = (l - d) / (1. - DARK_SHARE);
        room[c] = d - DARK_SHARE * panel[c];
    }
    (room, panel)
}

/// The pair's console line: the room and the panel by channel (counts per integration at code 8), with each window's codes.
pub fn pair_line(solves: u32, room: &[f32; CHIP_CHANNELS], panel: &[f32; CHIP_CHANNELS], dark: &Frame, lit: &Frame) -> String {
    let mut s = alloc::format!("tmd3719: pair A#{solves}: room");
    for c in 0..6 {
        let _ = write!(s, " {} {:.2}", CHIP_NAMES[c], room[c]);
    }
    s.push_str("; panel");
    for c in 0..6 {
        let _ = write!(s, " {} {:.2}", CHIP_NAMES[c], panel[c]);
    }
    let _ = writeln!(s, "; codes dark {:?} lit {:?}", &dark.gains[..6], &lit.gains[..6]);
    s
}
