//! ferros's own driver for the front light sensor, the TMD3719 under the panel (owner, 2026-12-05: Google's driver off the chip, docs/SENSORS.md "ferros drives the TMD3719").
//! The chip sits on the AoC's i2c0 at G#39, which the AP cannot reach; every register goes thru the AoC's USF I2C server (usf.rs `i2c_transfer`), one write or one write-then-read a request.
//! The register map is the datasheet's (ams OSRAM DS000748): ALS only, all eight channels (clear, red, green, blue, leakage, wideband, IR1, IR2), the gains and the integration ours, the chip's own AGC off.
//! Each integration starts on the panel's VSYNC (the TE2 line the registry's `te2_alignment` names) after SYNC_DELAY, and the chip writes its eight counts into its FIFO; the FIFO is read on the sensors loop's own wakes (the AoC's doorbell), at most every 2^-5 s, so no timer paces it and no integration is lost while the FIFO holds 64 entries (8 integrations, 66 ms at 120 Hz).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use ferros_sys::mailbox::light::{Chip as Frame, CHIP_CHANNELS, CHIP_NAMES};
use ferros_sys::{freq, now};

const BUS: &[u8] = b"i2c0\0";
/// The bus clock the server is asked for: the registry's `bus_freq_hz` and the chip's fastest (DS000748 Figure 11, 400 kHz).
const CLOCK: u32 = 400_000;
const ADDR: u8 = 0x39;

const ENABLE: u8 = 0x80;
const MEAS_MODE0: u8 = 0x81;
#[cfg_attr(not(feature = "tmd3719-sweep"), allow(dead_code))]
const ATIME: u8 = 0x84;
#[cfg_attr(not(feature = "tmd3719-sweep"), allow(dead_code))]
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
/// MEAS_MODE0 G#4F, Google's: ALS diodes on (bit 0), diode set B (bit 1), the proximity diodes on (bits 3:2, which put IR1 and IR2 into the FIFO: with them off it held six entries an integration, ADATA0 to ADATA5), CL_APF_VSYNC (bit 6).
/// IR1 and IR2 read 0 under the room's light with set A or B and at every gain to 4096x (2026-12-05); the datasheet names no other diode selection, so this stays for the test under a tungsten lamp.
const MEAS_ALS: u8 = 1 | 1 << 1 | 3 << 2 | 1 << 6;
/// MEAS_MODE1: FIFO_MODE 1, 32-bit entries.
const FIFO_32: u8 = 1;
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

/// The production window (2026-12-05, the fine sweep: docs/SENSORS.md "ferros drives the TMD3719" step 3): the panel's emission dips once each half frame, and the first dip's flat bottom, as a 0.1 ms window saw it, runs from 3841 to 4266 µs after the VSYNC edge; the window sits in it, 1420 cycles (3852 µs) after the edge, ATIME 0 and ASTEP 140 (141 × 2.7127 µs = 382 µs), ending at 4234 µs.
/// Google's was ATIME 0, ASTEP 588 (1.6 ms) at 124 cycles (the registry's `sync_delay_ns` 338136), across the edge's own dip and the lit plateau after it.
pub const START: Window = Window { atime: 0, astep: 140, sync_delay: 1420 };
/// The gains, MOD_GAIN codes by channel: colour, leakage and wideband 10 (2048x), which puts clear near 50 counts in this window at about 20 lux (an estimate from Google's lux beside ferros's counts, no meter: docs/SENSORS.md), under the window's analog full scale, 4 × 141 = 564, to about 200 lux; IR1 and IR2 11 (4096x), the chip's most, for the infrared test.
pub const GAINS: [u8; CHIP_CHANNELS] = [10, 10, 10, 10, 10, 10, 11, 11];

/// The FIFO read at most this often, on the loop's wakes: a 2^5th of a second, four frames at 120 Hz, half the FIFO.
const READ_EVERY_LOG2: u32 = 5;
/// Raw FIFO reads put on the console after a start, to read the entries' format off the device.
const RAW_SAID: u32 = 1 << 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Window {
    pub atime: u8,
    pub astep: u16,
    pub sync_delay: u16,
}

pub struct Tmd3719 {
    server: u32,
    pub window: Window,
    pub gains: [u8; CHIP_CHANNELS],
    last_read: u64,
    total: u32,
    lost: u16,
    raw_said: u32,
}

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
    fn read(&self, reg: u8, n: u32) -> Option<Vec<u8>> {
        match crate::usf::i2c_transfer(self.server, BUS, CLOCK, ADDR, &[reg], n) {
            Some((0, d, _)) if d.len() == n as usize => Some(d),
            _ => None,
        }
    }

    /// Find the server, check the chip's ID, and start ferros's ALS with `window` and `gains`; the settings read back on the console.
    pub fn start(window: Window, gains: [u8; CHIP_CHANNELS], out: &mut String) -> Option<Tmd3719> {
        let Some(server) = crate::usf::server(&crate::usf::I2C_BUS) else {
            out.push_str("tmd3719: the AoC's I2C server did not answer Get server: no light sensor\n");
            return None;
        };
        let mut t = Tmd3719 { server, window, gains, last_read: 0, total: 0, lost: 0, raw_said: 0 };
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
        let w = self.window;
        let g = self.gains;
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

    /// New gains (MOD_GAIN codes by channel), the ALS stopped and started again around the write. The servers' statuses, in order.
    #[cfg_attr(not(feature = "tmd3719-sweep"), allow(dead_code))]
    pub fn set_gains(&mut self, g: [u8; CHIP_CHANNELS]) -> [u32; 3] {
        self.gains = g;
        let pair = |a: u8, b: u8| a & 15 | (b & 15) << 4;
        [self.write(ENABLE, &[PON]), self.write(MOD_GAIN, &[pair(g[0], g[1]), pair(g[2], g[3]), pair(g[4], g[5]), pair(g[6], g[7])]), self.write(ENABLE, &[PON | AEN])]
    }

    /// A new window: the ALS stopped, the timing and the delay written, the FIFO cleared, the ALS started again. The servers' statuses, in order.
    #[cfg_attr(not(feature = "tmd3719-sweep"), allow(dead_code))]
    pub fn set_window(&mut self, w: Window) -> [u32; 5] {
        self.window = w;
        [
            self.write(ENABLE, &[PON]),
            self.write(SYNC_DELAY, &[w.sync_delay as u8, (w.sync_delay >> 8) as u8 & 0x7F]),
            self.write(ATIME, &[w.atime, w.astep as u8, (w.astep >> 8) as u8]),
            self.write(CONTROL, &[FIFO_CLR]),
            self.write(ENABLE, &[PON | AEN]),
        ]
    }

    /// On a loop wake: when 2^-5 s has passed since the last read, the FIFO's whole integrations read and summed. The frame, or None (too soon, nothing whole yet, or the server failed).
    pub fn poll(&mut self, out: &mut String) -> Option<Frame> {
        let t = now();
        if t.wrapping_sub(self.last_read) < freq() >> READ_EVERY_LOG2 {
            return None;
        }
        self.read_fifo(out)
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
        // An integration is counted at each ADATA0 entry.
        let mut sums = [0u32; CHIP_CHANNELS];
        let mut frames = 0usize;
        for e in d.chunks_exact(4) {
            let c = (e[3] >> 3) as usize & (CHIP_CHANNELS - 1);
            sums[c] = sums[c].wrapping_add(e[0] as u32 | (e[1] as u32) << 8 | (e[2] as u32) << 16);
            frames += (c == 0) as usize;
        }
        if self.raw_said < RAW_SAID {
            self.raw_said += 1;
            let a = self.read(ADATA, 25);
            let _ = writeln!(out, "tmd3719: FIFO_STATUS G#{st:02X}, A#{frames} integrations: [{}]; ADATA now [{}]", hex(&d), a.as_deref().map(hex).unwrap_or_default());
        }
        if frames == 0 {
            return None;
        }
        self.total = self.total.wrapping_add(frames as u32);
        Some(Frame { total: self.total, frames: frames as u32, at: t, astep: self.window.astep, atime: self.window.atime, sync_delay: self.window.sync_delay, lost: self.lost, gains: self.gains, sums })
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
/// This one, the fine sweep: a 0.1 ms window (ATIME 0, ASTEP 36: 37 × 2.7127 µs = 100 µs, whose analog full scale is 4 × 37 = 148 counts) across one half-frame period, 4166 µs, centred on the first slot: from 672 cycles (1823 µs) in 64 steps of 24 cycles (65 µs), every gain code 7 (256x), which puts the white plateau near 75, under the full scale.
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_GAIN: u8 = 7;
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_ASTEP: u16 = 36;
#[cfg(feature = "tmd3719-sweep")]
const SWEEP_FROM: u16 = 672;

#[cfg(feature = "tmd3719-sweep")]
pub fn sweep(t: &mut Tmd3719, out: &mut String) {
    let gains = [SWEEP_GAIN; CHIP_CHANNELS];
    let g = t.set_gains(gains);
    let _ = writeln!(out, "tmd3719: blank sweep: brightness preference A#{}, white preference A#{}, every gain code A#{SWEEP_GAIN}, ASTEP A#{SWEEP_ASTEP} (writes {g:?})", ferros_sys::pref(ferros_sys::PREF_BRIGHTNESS), ferros_sys::pref(ferros_sys::PREF_WHITE));
    const STEPS: u16 = 1 << 6;
    const STEP: u16 = 24;
    const WANT: u32 = 1 << 4;
    for k in 0..STEPS {
        let w = Window { atime: 0, astep: SWEEP_ASTEP, sync_delay: SWEEP_FROM + k * STEP };
        let st = t.set_window(w);
        let (mut frames, mut sums, mut reads) = (0u32, [0u32; CHIP_CHANNELS], 0u32);
        while frames < WANT && reads < 1 << 12 {
            reads += 1;
            if let Some(f) = t.read_fifo(&mut String::new()) {
                frames += f.frames;
                for c in 0..CHIP_CHANNELS {
                    sums[c] = sums[c].wrapping_add(f.sums[c]);
                }
            }
        }
        let sat = t.read(ADATA, 1).map(|a| a[0]).unwrap_or(0xFF);
        let us = (SWEEP_FROM + k * STEP) as u32 * 27127 / 10000;
        let per = |c: usize| if frames == 0 { 0 } else { sums[c] / frames };
        let _ = writeln!(out, "tmd3719: blank sweep delay A#{us} clear A#{} (summed A#{}, A#{frames} integrations in A#{reads} reads, ASTATUS G#{sat:02X}, writes {st:?}; per integration red A#{} green A#{} blue A#{} leakage A#{} wideband A#{} ir1 A#{} ir2 A#{})", per(0), sums[0], per(1), per(2), per(3), per(4), per(5), per(6), per(7));
    }
}

/// The infrared channels on the console once a second (owner, 2026-12-05: the tungsten test, the lamp held to the glass): the second's integrations, IR1, IR2, wideband and clear summed over them.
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
        if f.at.wrapping_sub(self.from) < freq() {
            return None;
        }
        let s = &self.sums;
        let line = alloc::format!("tmd3719: ir A#{} integrations: ir1 A#{} ir2 A#{} (code A#{} A#{}) wideband A#{} clear A#{} leakage A#{}\n", self.frames, s[6], s[7], f.gains[6], f.gains[7], s[5], s[0], s[4]);
        *self = IrSecond { from: f.at, frames: 0, sums: [0; CHIP_CHANNELS] };
        Some(line)
    }
}
