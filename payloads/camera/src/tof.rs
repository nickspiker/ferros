//! The main module's laser ranger (owner, 2026-11-30, on a distance puck: "pro is plugged in if you want to see about getting a few numbers in a circle"): ST's VL53L8CX, a multizone time-of-flight sensor, at G#29 on the main camera's bus (hsi2c_1), powered with the main module (kernel camera_power.rs drives its reset, gpp15-0, high in the main's sequence).
//!
//! Its driver is ST's Ultra Lite Driver (ULD, BSD-3-Clause; stm32duino/VL53L8CX), ported to the steps this needs: boot, the firmware download, the calibration from its NVM, the default configuration, ranging at 4 x 4 zones, and the results.
//! Android's own open of the camera begins with the same boot (docs/oracle/CAMERA.md: G#F0 at G#0000, G#0C at G#0001, the boot poll at G#06, G#0E = 1, the page switches, the poll at G#21).
//! ST's firmware (86016 bytes), default configuration (972), default crosstalk (776) and NVM command (40) come from the vault (`cam.tof.fw`, `cam.tof.config`, `cam.tof.xtalk`, `cam.tof.nvm`): local, extracted from ST's driver, never the repository.
//!
//! Every register is 16-bit, big-endian on the wire; the firmware's own data is 32-bit words byte-swapped (`swap`). Reads go in pieces of the controller's receive FIFO (64 bytes): a read waits for its whole transfer before the FIFO is drained.

use super::*;
use alloc::vec::Vec;

const AT: u8 = 0x29;
const UI_CMD_STATUS: u16 = 0x2C00;
const UI_CMD_START: u16 = 0x2C04;
const UI_CMD_END: u16 = 0x2FFF;
const NVM_DATA: usize = 492;
const OFFSET: usize = 488;
const XTALK: usize = 776;
const FW: usize = 0x15000;
/// The firmware's checksum as ST's driver checks it after the download.
const FW_CRC: u32 = 0x0C0B_6C9E;
/// The bus clock's divider while the ranger is driven (`Bus::divider`): the kernel's 7 runs about 200 kHz (the 84 KiB firmware took 4.05 s, 2026-12-03); 1 is four times that, under the chip's 1 MHz.
pub const DIVIDER: u32 = 1;
/// The most zones a frame has: 8 x 8 (`resolution`); the default configuration's are 4 x 4.
pub const ZONES: usize = 64;

/// The result blocks' indices (ST's `*_IDX`, one target a zone).
const METADATA_IDX: u16 = 0x54B4;
const NB_TARGET_IDX: u16 = 0xDB84;
const DISTANCE_IDX: u16 = 0xDF44;
const STATUS_IDX: u16 = 0xE084;
const SIGMA_IDX: u16 = 0xDEC4;
const REFLECTANCE_IDX: u16 = 0xE044;
const SIGNAL_IDX: u16 = 0xDBC4;

/// One frame: its zones (16 or 64, rows of 4 or 8 from the top-left as the chip lays them out), each zone's distance (mm) and ST's target status (5 and 9 valid; 255 no target), and the die's temperature.
pub struct Frame {
    pub zones: usize,
    pub mm: [i16; ZONES],
    /// The chip's own estimate of each range's error, mm (ST's range sigma, its 128ths rounded): the zone's confidence, continuous (the owner, 2026-12-03: "colour green to red on confidence").
    pub sigma: [u16; ZONES],
    /// The chip's estimate of each zone's reflectance at 940 nm, percent (ST's halves rounded): the material (the owner, 2026-12-03: "it does appear to depend on material"; "We have another colour channel open. Yellow/blue").
    pub reflectance: [u8; ZONES],
    /// The return's strength: the signal rate per SPAD, kcps (ST's 2048ths, held to a u16): the red of the depth puck (the owner, 2026-12-03: "red return strength").
    pub signal: [u16; ZONES],
    pub status: [u8; ZONES],
    pub targets: [u8; ZONES],
    pub temp: i8,
}

/// The ranger on its bus, and what a session keeps: the results' size and the frame count last read.
pub struct Tof<'a> {
    bus: &'a Bus,
    read: usize,
    count: u8,
    /// The zones ranged (16 or 64), and the calibration kept for a change of them: the NVM's offsets and the default crosstalk.
    res: usize,
    nvm: [u8; NVM_DATA],
    xtalk: Vec<u8>,
}

fn ms(n: u64) {
    ferros_sys::sleep_until(ferros_sys::now() + ferros_sys::freq() * n / 1000);
}

/// Each 32-bit word's bytes reversed (ST's `SwapBuffer`): the firmware's words to and from the wire.
fn swap(b: &mut [u8]) {
    for w in b.chunks_exact_mut(4) {
        w.reverse();
    }
}

impl<'a> Tof<'a> {
    pub fn on(bus: &'a Bus) -> Tof<'a> {
        Tof { bus, read: 0, count: 255, res: 16, nvm: [0; NVM_DATA], xtalk: Vec::new() }
    }

    fn wr(&self, reg: u16, v: u8) -> Result<(), &'static str> {
        self.bus.write(AT, &[(reg >> 8) as u8, reg as u8, v]).map_err(|_| "a register write was not taken")
    }

    fn rd(&self, reg: u16) -> Result<u8, &'static str> {
        let mut b = [0u8; 1];
        self.bus.write_read(AT, &[(reg >> 8) as u8, reg as u8], &mut b).map_err(|_| "a register read did not answer")?;
        Ok(b[0])
    }

    /// `data` written from `reg` on, in pieces of 2^12 bytes, each with its own address.
    fn wr_multi(&self, reg: u16, data: &[u8]) -> Result<(), &'static str> {
        let mut buf = Vec::with_capacity(2 + (1 << 12));
        for (k, piece) in data.chunks(1 << 12).enumerate() {
            let at = reg as usize + (k << 12);
            buf.clear();
            buf.extend_from_slice(&[(at >> 8) as u8, at as u8]);
            buf.extend_from_slice(piece);
            self.bus.write(AT, &buf).map_err(|_| "a block write was not taken")?;
        }
        Ok(())
    }

    /// `out` read from `reg` on, in pieces of the receive FIFO's 64 bytes.
    fn rd_multi(&self, reg: u16, out: &mut [u8]) -> Result<(), &'static str> {
        for (k, piece) in out.chunks_mut(1 << 6).enumerate() {
            let at = reg as usize + (k << 6);
            self.bus.write_read(AT, &[(at >> 8) as u8, at as u8], piece).map_err(|_| "a block read did not answer")?;
        }
        Ok(())
    }

    /// ST's `poll_for_answer`: `size` bytes at `reg` read every millisecond (ST's own every 10 ms: a cycle's start and sleep were mostly waiting, 2026-12-03) until byte `pos` masked is `want`; 2 s, or the firmware's error byte (the third at 7F or over), end it. WHY a deadline: the chip's own answer time bounds it, and a chip that never answers must not hang the driver.
    fn answer(&self, size: usize, pos: usize, reg: u16, mask: u8, want: u8) -> Result<(), &'static str> {
        let mut b = [0u8; 4];
        for _ in 0..2000 {
            self.rd_multi(reg, &mut b[..size])?;
            ms(1);
            if size >= 4 && b[2] >= 0x7F {
                return Err("the ranger's firmware said an error");
            }
            if b[pos] & mask == want {
                return Ok(());
            }
        }
        Err("the ranger did not answer in 2 s")
    }

    /// ST's `poll_for_mcu_boot`: GO2 status 0 read every millisecond until its bit 7 with status 1's bit 0 says booted, or its own bit 0 is set, which ends ST's wait too; half a second at most. Only the bus fails it: the firmware's checksum, read next, says whether the boot took.
    fn mcu_boot(&self) -> Result<(), &'static str> {
        for _ in 0..500 {
            let s0 = self.rd(0x06)?;
            if s0 & 0x80 != 0 && self.rd(0x07)? & 0x01 != 0 {
                return Ok(());
            }
            ms(1);
            if s0 & 0x01 != 0 {
                return Ok(());
            }
        }
        Ok(())
    }

    /// ST's `dci_write_data`: `data` (32-bit words) to the firmware's variable `index`, behind its header and footer, ending at the command area's end.
    fn dci_write(&self, index: u16, data: &[u8]) -> Result<(), &'static str> {
        let n = data.len();
        let mut b = Vec::with_capacity(n + 12);
        b.extend_from_slice(&[(index >> 8) as u8, index as u8, ((n & 0xFF0) >> 4) as u8, ((n & 0xF) << 4) as u8]);
        let at = b.len();
        b.extend_from_slice(data);
        swap(&mut b[at..at + n]);
        b.extend_from_slice(&[0, 0, 0, 0x0F, 0x05, 0x01, ((n + 8) >> 8) as u8, (n + 8) as u8]);
        self.wr_multi(UI_CMD_END - (n as u16 + 12) + 1, &b)?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)
    }

    /// ST's `dci_read_data`: the firmware's variable `index`, `n` bytes.
    fn dci_read(&self, index: u16, n: usize) -> Result<Vec<u8>, &'static str> {
        let cmd = [(index >> 8) as u8, index as u8, ((n & 0xFF0) >> 4) as u8, ((n & 0xF) << 4) as u8, 0, 0, 0, 0x0F, 0, 0x02, 0, 0x08];
        self.wr_multi(UI_CMD_END - 11, &cmd)?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)?;
        let mut b = alloc::vec![0u8; n + 12];
        self.rd_multi(UI_CMD_START, &mut b)?;
        swap(&mut b);
        Ok(b[4..4 + n].to_vec())
    }

    /// The device's and revision's bytes (G#F0, G#0C for a VL53L8CX).
    pub fn id(&self) -> Result<(u8, u8), &'static str> {
        self.wr(0x7FFF, 0)?;
        Ok((self.rd(0x0000)?, self.rd(0x0001)?))
    }

    /// ST's `init`: the boot, the firmware download and its checksum, the calibration from the NVM (offsets, sent for 4 x 4), the default crosstalk and configuration, one target a zone, continuous ranging.
    pub fn init(&mut self, g: u64, fw: &[u8], config: &[u8], xtalk: &[u8], nvm_cmd: &[u8]) -> Result<(), &'static str> {
        if fw.len() != FW || xtalk.len() != XTALK {
            return Err("the vault's firmware or crosstalk is not ST's size");
        }
        // Each stage's time, said as it ends (the owner, 2026-12-03, on the 8.6 s boot: "I'd presume that's its internal bringup stuffs?": measured, not presumed).
        let t0 = ferros_sys::now();
        let mut last = t0;
        let mut stage = |what: &str| {
            let now = ferros_sys::now();
            let mut l = super::Line { b: [0; 256], n: 0 };
            let _ = write!(l, "camera: ranger boot: {what} in A#{} ms (A#{} ms so far)\n", (now - last) * 1000 / ferros_sys::freq(), (now - t0) * 1000 / ferros_sys::freq());
            ferros_sys::console_flash(g, &l.b[..l.n]);
            last = now;
        };
        // The software reboot.
        self.wr(0x7FFF, 0x00)?;
        self.wr(0x0009, 0x04)?;
        self.wr(0x000F, 0x40)?;
        self.wr(0x000A, 0x03)?;
        self.rd(0x7FFF)?;
        self.wr(0x000C, 0x01)?;
        for (r, v) in [(0x0101, 0x00), (0x0102, 0x00), (0x010A, 0x01), (0x4002, 0x01), (0x4002, 0x00), (0x010A, 0x03), (0x0103, 0x01), (0x000C, 0x00), (0x000F, 0x43)] {
            self.wr(r, v)?;
        }
        ms(1);
        self.wr(0x000F, 0x40)?;
        self.wr(0x000A, 0x01)?;
        ms(100);
        // Booted: G#06 reads 1.
        self.wr(0x7FFF, 0x00)?;
        self.answer(1, 0, 0x06, 0xFF, 1)?;
        stage("the reset and its 100 ms");
        self.wr(0x000E, 0x01)?;
        self.wr(0x7FFF, 0x02)?;
        // The firmware's access on.
        self.wr(0x7FFF, 0x01)?;
        self.wr(0x06, 0x01)?;
        self.answer(1, 0, 0x21, 0xFF, 0x04)?;
        self.wr(0x7FFF, 0x00)?;
        // The host's access to GO1.
        self.rd(0x7FFF)?;
        self.wr(0x0C, 0x01)?;
        // Power on.
        self.wr(0x7FFF, 0x00)?;
        for (r, v) in [(0x101, 0x00), (0x102, 0x00), (0x010A, 0x01), (0x4002, 0x01), (0x4002, 0x00), (0x010A, 0x03), (0x103, 0x01), (0x400F, 0x00), (0x21A, 0x43), (0x21A, 0x03), (0x21A, 0x01), (0x21A, 0x00), (0x219, 0x00), (0x21B, 0x00)] {
            self.wr(r, v)?;
        }
        // The MCU woken.
        self.wr(0x7FFF, 0x00)?;
        self.rd(0x7FFF)?;
        self.wr(0x7FFF, 0x01)?;
        // The firmware into its three pages.
        self.wr(0x7FFF, 0x09)?;
        self.wr_multi(0, &fw[..0x8000])?;
        self.wr(0x7FFF, 0x0A)?;
        self.wr_multi(0, &fw[0x8000..0x10000])?;
        self.wr(0x7FFF, 0x0B)?;
        self.wr_multi(0, &fw[0x10000..0x15000])?;
        self.wr(0x7FFF, 0x01)?;
        stage("the firmware's 84 KiB over the bus");
        // Downloaded: checked by the chip.
        self.wr(0x7FFF, 0x01)?;
        self.wr(0x06, 0x03)?;
        ms(5);
        self.wr(0x7FFF, 0x00)?;
        self.rd(0x7FFF)?;
        self.wr(0x0C, 0x01)?;
        // The MCU reset, then its boot.
        self.wr(0x7FFF, 0x00)?;
        for (r, v) in [(0x114, 0x00), (0x115, 0x00), (0x116, 0x42), (0x117, 0x00), (0x0B, 0x00)] {
            self.wr(r, v)?;
        }
        self.rd(0x7FFF)?;
        self.wr(0x0C, 0x00)?;
        self.wr(0x0B, 0x01)?;
        self.mcu_boot()?;
        self.wr(0x7FFF, 0x02)?;
        stage("the MCU's boot");
        // The firmware's checksum.
        let mut crc = [0u8; 4];
        self.rd_multi(0x2FFC, &mut crc)?;
        if u32::from_be_bytes(crc) != FW_CRC {
            return Err("the ranger's firmware checksum is not ST's");
        }
        // The offsets from the NVM, sent for 4 x 4 zones.
        self.wr_multi(0x2FD8, nvm_cmd)?;
        self.answer(4, 0, UI_CMD_STATUS, 0xFF, 2)?;
        let mut nvm = [0u8; NVM_DATA];
        self.rd_multi(UI_CMD_START, &mut nvm)?;
        self.nvm = nvm;
        self.xtalk = xtalk.to_vec();
        self.res = 16;
        self.send_offset()?;
        self.send_xtalk()?;
        stage("the NVM's offsets and the crosstalk");
        // The default configuration.
        self.wr_multi(0x2C34, config)?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)?;
        stage("the configuration");
        // One target a zone (ST's pipe control), continuous ranging (single range off: its word 1 as ST writes it).
        self.dci_write(0xDB80, &[1, 0, 1, 0])?;
        self.dci_write(0xD964, &1u32.to_le_bytes())
    }

    /// ST's `set_resolution`: 16 or 64 zones, the zone layout and its DSS set as ST sets them, then the offsets and crosstalk sent again for them. Before the rate, which ST sets after it.
    pub fn resolution(&mut self, res: usize) -> Result<(), &'static str> {
        let (dss, side, step, one) = if res == 64 { (16, 8, 4, 1) } else { (64, 4, 8, 4) };
        let mut d = self.dci_read(0xAD38, 16)?;
        d[0x04] = dss;
        d[0x06] = dss;
        d[0x09] = one;
        self.dci_write(0xAD38, &d)?;
        let mut z = self.dci_read(0x5450, 8)?;
        z[0x00] = side;
        z[0x01] = side;
        z[0x04] = step;
        z[0x05] = step;
        self.dci_write(0x5450, &z)?;
        self.res = if res == 64 { 64 } else { 16 };
        self.send_offset()?;
        self.send_xtalk()
    }

    /// ST's `set_integration_time_ms`: how long each frame's laser and SPADs run, 2 to 1000 ms (ST's bounds; the default 5), within the frame's period; longer reaches darker targets (the range grows about with its square root) and costs its share of the laser's time.
    pub fn integration(&self, ms: u32) -> Result<(), &'static str> {
        if !(2..=1000).contains(&ms) {
            return Err("an integration time outside ST's 2 to 1000 ms");
        }
        let mut d = self.dci_read(0x545C, 20)?;
        d[..4].copy_from_slice(&(ms * 1000).to_le_bytes());
        self.dci_write(0x545C, &d)
    }

    /// ST's `set_ranging_frequency_hz`: frames a second, the variable's second byte (ST allows 1 to 60 at 4 x 4, 1 to 15 at 8 x 8).
    pub fn rate(&self, hz: u8) -> Result<(), &'static str> {
        let mut f = self.dci_read(0x5458, 4)?;
        f[1] = hz;
        self.dci_write(0x5458, &f)
    }

    /// ST's `send_offset_data`: the NVM's offsets as they are for 8 x 8, or for 4 x 4 each zone the mean of its four 8 x 8 ones; behind ST's footer.
    fn send_offset(&self) -> Result<(), &'static str> {
        let mut t = self.nvm;
        if self.res == 16 {
            t[0x10..0x18].copy_from_slice(&[0x0F, 0x04, 0x04, 0x00, 0x08, 0x10, 0x10, 0x07]);
            swap(&mut t[..OFFSET]);
            let sig = |t: &[u8], k: usize| u32::from_le_bytes(t[0x3C + 4 * k..0x40 + 4 * k].try_into().unwrap());
            let rng = |t: &[u8], k: usize| i16::from_le_bytes(t[0x140 + 2 * k..0x142 + 2 * k].try_into().unwrap()) as i32;
            let mut s = [0u32; 64];
            let mut r = [0i16; 64];
            for j in 0..4 {
                for i in 0..4 {
                    let z = [2 * i + 16 * j, 2 * i + 16 * j + 1, 2 * i + 16 * j + 8, 2 * i + 16 * j + 9];
                    // The four zones' sum: each a u32 of photon counts, their sum within u32 as ST's own sum is.
                    s[i + 4 * j] = z.iter().map(|&k| sig(&t, k)).fold(0u32, |a, v| a.wrapping_add(v)) / 4;
                    r[i + 4 * j] = (z.iter().map(|&k| rng(&t, k)).sum::<i32>() / 4) as i16;
                }
            }
            for k in 0..64 {
                t[0x3C + 4 * k..0x40 + 4 * k].copy_from_slice(&s[k].to_le_bytes());
                t[0x140 + 2 * k..0x142 + 2 * k].copy_from_slice(&r[k].to_le_bytes());
            }
            swap(&mut t[..OFFSET]);
        }
        // ST moves the buffer down 8 bytes, its last four from the NVM's read past the offsets.
        t.copy_within(8..OFFSET + 4, 0);
        t[0x1E0..0x1E8].copy_from_slice(&[0, 0, 0, 0x0F, 0x03, 0x01, 0x01, 0xE4]);
        self.wr_multi(0x2E18, &t[..OFFSET])?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)
    }

    /// ST's `send_xtalk_data`: the default crosstalk as it is for 8 x 8, or for 4 x 4 each zone the mean of its four 8 x 8 ones with ST's 4 x 4 profile.
    fn send_xtalk(&self) -> Result<(), &'static str> {
        let mut t = [0u8; XTALK];
        t.copy_from_slice(&self.xtalk);
        if self.res == 16 {
            t[0x08..0x10].copy_from_slice(&[0x0F, 0x04, 0x04, 0x17, 0x08, 0x10, 0x10, 0x07]);
            t[0x20..0x28].copy_from_slice(&[0x00, 0x78, 0x00, 0x08, 0x00, 0x00, 0x00, 0x08]);
            swap(&mut t);
            let sig = |t: &[u8], k: usize| u32::from_le_bytes(t[0x34 + 4 * k..0x38 + 4 * k].try_into().unwrap());
            let mut s = [0u32; 64];
            for j in 0..4 {
                for i in 0..4 {
                    let z = [2 * i + 16 * j, 2 * i + 16 * j + 1, 2 * i + 16 * j + 8, 2 * i + 16 * j + 9];
                    s[i + 4 * j] = z.iter().map(|&k| sig(&t, k)).fold(0u32, |a, v| a.wrapping_add(v)) / 4;
                }
            }
            for k in 0..64 {
                t[0x34 + 4 * k..0x38 + 4 * k].copy_from_slice(&s[k].to_le_bytes());
            }
            swap(&mut t);
            t[0x134..0x138].copy_from_slice(&[0xA0, 0xFC, 0x01, 0x00]);
            t[0x78..0x7C].fill(0);
        }
        self.wr_multi(0x2CF8, &t)?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)
    }

    /// ST's `start_ranging` with the outputs this reads (the mandatory three, targets detected, distance, status): the result's size worked out as the firmware will lay it out, the list and its enables sent, the session started, its size and the laser's safety checked.
    pub fn start(&mut self) -> Result<(), &'static str> {
        let mut out: [u32; 12] = [0x0000_000D, 0x54B4_00C0, 0x54C0_0040, 0x54D0_0104, 0x55D0_0404, 0xDB84_0401, 0xDBC4_0404, 0xDEC4_0402, 0xDF44_0402, 0xE044_0401, 0xE084_0401, 0xD858_08C0];
        let enables: [u32; 4] = [0x7 | 32 | 64 | 128 | 256 | 512 | 1024, 0, 0, 0xC000_0000];
        let mut size = 0usize;
        for (k, bh) in out.iter_mut().enumerate() {
            if enables[k / 32] >> (k % 32) & 1 == 0 {
                continue;
            }
            let kind = *bh & 0xF;
            if (1..0x0D).contains(&kind) {
                // Per zone: one value a zone (ST's ambient block, G#54D0 to 960 past it) or one a zone a target, which with one target a zone is the same.
                let n = self.res;
                *bh = (*bh & 0xFFFF_000F) | (n as u32) << 4;
                size += kind as usize * n;
            } else {
                size += (*bh >> 4 & 0xFFF) as usize;
            }
            size += 4;
        }
        size += 24;
        self.read = size;
        let mut list = [0u8; 48];
        for (k, bh) in out.iter().enumerate() {
            list[4 * k..4 * k + 4].copy_from_slice(&bh.to_le_bytes());
        }
        self.dci_write(0xD980, &list)?;
        let mut head = [0u8; 8];
        head[..4].copy_from_slice(&(size as u32).to_le_bytes());
        head[4..].copy_from_slice(&13u32.to_le_bytes());
        self.dci_write(0xD968, &head)?;
        let mut en = [0u8; 16];
        for (k, e) in enables.iter().enumerate() {
            en[4 * k..4 * k + 4].copy_from_slice(&e.to_le_bytes());
        }
        self.dci_write(0xD970, &en)?;
        // The interrupt mode's bypass (ST's "xshut bypass"), then the session.
        self.wr(0x7FFF, 0x00)?;
        self.wr(0x09, 0x05)?;
        self.wr(0x7FFF, 0x02)?;
        self.wr_multi(UI_CMD_END - 3, &[0x00, 0x03, 0x00, 0x00])?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)?;
        let ui = self.dci_read(0x5440, 12)?;
        if u16::from_le_bytes([ui[8], ui[9]]) as usize != size {
            return Err("the ranger's result size is not the one worked out");
        }
        if self.dci_read(0xE0C4, 8)?[6] != 0 {
            return Err("the ranger reports a laser safety fault");
        }
        self.count = 255;
        Ok(())
    }

    /// ST's `check_data_ready`: a new frame's count, its status bytes as a finished frame's.
    pub fn ready(&mut self) -> Result<bool, &'static str> {
        let mut b = [0u8; 4];
        self.rd_multi(0x0000, &mut b)?;
        if b[0] != self.count && b[0] != 255 && b[1] == 0x05 && b[2] & 0x05 == 0x05 && b[3] & 0x10 == 0x10 {
            self.count = b[0];
            return Ok(true);
        }
        if b[3] & 0x80 != 0 {
            return Err("the ranger's GO2 reports an error");
        }
        Ok(false)
    }

    /// ST's `get_ranging_data`: the frame read whole, its blocks walked, each zone's distance (the firmware's quarter millimetres), status and targets, the die's temperature; a frame whose header and footer ids differ is corrupt.
    pub fn frame(&mut self) -> Result<Frame, &'static str> {
        let mut t = alloc::vec![0u8; self.read];
        self.rd_multi(0x0000, &mut t)?;
        self.count = t[0];
        swap(&mut t);
        let n = self.res;
        let mut f = Frame { zones: n, mm: [0; ZONES], sigma: [0; ZONES], reflectance: [0; ZONES], signal: [0; ZONES], status: [255; ZONES], targets: [0; ZONES], temp: 0 };
        let mut i = 16;
        while i + 4 <= self.read {
            let bh = u32::from_le_bytes(t[i..i + 4].try_into().unwrap());
            let (kind, n, idx) = ((bh & 0xF) as usize, (bh >> 4 & 0xFFF) as usize, (bh >> 16) as u16);
            let size = if kind > 1 && kind < 0x0D { kind * n } else { n };
            // WHY the bound: the block's size is the chip's word, and the walk ends on the frame's footer (ST's loop runs off it the same way); past the frame read is nothing to read.
            if i + 4 + size > self.read {
                break;
            }
            let d = &t[i + 4..i + 4 + size];
            match idx {
                METADATA_IDX => f.temp = t[i + 12] as i8,
                NB_TARGET_IDX => f.targets[..n].copy_from_slice(&d[..n]),
                DISTANCE_IDX => {
                    for z in 0..n {
                        f.mm[z] = i16::from_le_bytes([d[2 * z], d[2 * z + 1]]) / 4;
                    }
                }
                STATUS_IDX => f.status[..n].copy_from_slice(&d[..n]),
                SIGNAL_IDX => {
                    for z in 0..n {
                        // WHY the bound: the rate is the chip's u32 in 2048ths; past a u16 of kcps it is as strong as the puck's red can show.
                        f.signal[z] = (u32::from_le_bytes(d[4 * z..4 * z + 4].try_into().unwrap()) >> 11).min(65535) as u16;
                    }
                }
                REFLECTANCE_IDX => {
                    for z in 0..n {
                        f.reflectance[z] = (d[z] + 1) >> 1;
                    }
                }
                SIGMA_IDX => {
                    for z in 0..n {
                        f.sigma[z] = (u16::from_le_bytes([d[2 * z], d[2 * z + 1]]) + 64) >> 7;
                    }
                }
                _ => {}
            }
            i += 4 + size;
        }
        for z in 0..n {
            if f.targets[z] == 0 {
                f.status[z] = 255;
            }
        }
        let head = u16::from_be_bytes([t[8], t[9]]);
        let foot = u16::from_be_bytes([t[self.read - 4], t[self.read - 3]]);
        if head != foot {
            return Err("a corrupt frame (its header and footer ids differ)");
        }
        Ok(f)
    }

    /// ST's `set_power_mode(SLEEP)`: the chip asleep with its firmware and configuration kept (the ranging stopped first), its MCU and rails quiet, until `wake`.
    pub fn sleep(&self) -> Result<(), &'static str> {
        self.wr(0x7FFF, 0x00)?;
        self.wr(0x09, 0x02)?;
        self.answer(1, 0, 0x06, 0x01, 0)?;
        self.wr(0x7FFF, 0x02)
    }

    /// ST's `set_power_mode(WAKEUP)` from `sleep` (not deep sleep: nothing to download again).
    pub fn wake(&self) -> Result<(), &'static str> {
        self.wr(0x7FFF, 0x00)?;
        self.wr(0x09, 0x04)?;
        self.answer(1, 0, 0x06, 0x01, 1)?;
        self.wr(0x7FFF, 0x02)
    }

    /// ST's `stop_ranging`, its MCU stopped and the bypass undone.
    pub fn stop(&mut self) -> Result<(), &'static str> {
        let mut flag = [0u8; 4];
        self.rd_multi(0x2FFC, &mut flag)?;
        if u32::from_le_bytes(flag) != 0x4FF {
            self.wr(0x7FFF, 0x00)?;
            self.wr(0x15, 0x16)?;
            self.wr(0x14, 0x01)?;
            for _ in 0..5000 {
                if self.rd(0x06)? & 0x80 != 0 {
                    break;
                }
                ms(1);
            }
        }
        self.wr(0x7FFF, 0x00)?;
        self.wr(0x14, 0x00)?;
        self.wr(0x15, 0x00)?;
        self.wr(0x09, 0x04)?;
        self.wr(0x7FFF, 0x02)
    }
}

// ---------------------------------------------------------------- the session (RANGE_OPEN 14, RANGE_FRAME 15, RANGE_CLOSE 16)
//
// A puck ranges continuously while its circle shows (owner, 2026-12-02: the depth puck, 8 x 8 normalized in its circle): one thread here owns the main module and the ranger from RANGE_OPEN to RANGE_CLOSE, publishing each frame; the server answers RANGE_FRAME from the newest, holding a call until a frame past the caller's last has landed (the doorbell, `door_ring`), so nobody polls.
// A camera's OPEN takes the module back: the session is stopped first and the open waits for the thread to have powered it down (`close_and_wait`).

/// The session's state: off, booting (the firmware's download, 1.2 s), ranging (in any of its modes), or failed (the flash log says where; the next RANGE_OPEN starts again).
pub const OFF: u64 = 0;
pub const BOOTING: u64 = 1;
pub const RANGING: u64 = 2;
pub const FAILED: u64 = 3;
pub static STATE: AtomicU64 = AtomicU64::new(OFF);
/// Asked to stop (RANGE_CLOSE, its opener gone, a camera open of another module): the thread stops the ranger and gives the module's power back at its next look.
static STOP: AtomicBool = AtomicBool::new(false);
/// The mode changed (RANGE_OPEN on a live session with another rate or integration): the thread takes the new one in place, the session and its generation kept (the Depth puck's small and large, Lumis's ready and live, 2026-12-03).
static CHANGE: AtomicBool = AtomicBool::new(false);
/// A read asked of a ready session (RANGE_FRAME while ready, from the server): one cycle, its frame published.
static ASK: AtomicBool = AtomicBool::new(false);
/// What the session thread waits on between reads (the server wakes it for a stop, a change or an ask).
static BELL: AtomicU64 = AtomicU64::new(0);
/// Frames published since the session began: the newest is `LATEST`, its bytes written before this count moves (Release), read after it (Acquire) and checked unchanged after the copy.
pub static SEQ: AtomicU64 = AtomicU64::new(0);
/// A frame as RANGE_FRAME answers it after its head: the die's temperature, the zones, then each zone's distance (mm, i16), status, sigma (mm, u16), reflectance (percent, u8) and signal (kcps a SPAD, u16).
pub const FRAME_BYTES: usize = 2 + 8 * ZONES;
/// The statuses the session's frames carried (ST's codes 0 to 15, 255 as 15), said every 2^6 frames: what the materials in front return (the owner, 2026-12-03: "sometimes I do not get any distance").
static mut STATUSES: [u32; 16] = [0; 16];
static mut STATUS_FRAMES: u32 = 0;
static mut LATEST: [u8; FRAME_BYTES] = [0; FRAME_BYTES];
static mut STACK: [u8; 1 << 16] = [0; 1 << 16];

/// The session's rate (RANGE_OPEN's byte): 0 ready (booted and asleep, a read on each RANGE_FRAME: Lumis's focus tap, 2026-12-03), reads a second, or with bit 7 set the seconds between reads (`mode_of`).
static RATE: AtomicU64 = AtomicU64::new(0);
/// The session's integration time, ms (RANGE_OPEN's third byte, times 4; 0 ST's default 5 ms): the laser on for that long each frame (the owner, 2026-12-03: "can we shine it so I can look with my cam"; and the range on dark targets).
static INTEGRATION: AtomicU64 = AtomicU64::new(0);
/// The chip's own rate while reads are cycled thru sleep or asked one at a time: its fastest at 8 x 8, so each read's frame comes soonest and the stop after it waits the least (at the session's own 1 Hz the stop waited most of a period: 377 ms of a 554 ms cycle, 2026-12-03).
const CYCLE_CHIP_HZ: u8 = 15;
/// At this rate and under, each read is its own cycle thru ST's sleep (owner, 2026-12-03, "go for it": the chip woken, one frame ranged, stopped, put to sleep, left until the next read is due), so the session's standing cost is the chip asleep, not its MCU and rails awake between frames (62 mW measured). Above it the ranging runs continuously.
const CYCLE_HZ: u64 = 2;

/// How a session ranges: asleep until asked (ready), a read every `period` ticks each a cycle thru sleep, or continuously at `rate` a second.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Ready,
    Cycled(u64),
    Live(u64),
}

/// The rate byte's mode: 0 ready; bit 7 set, the low bits seconds between reads (always cycled); else reads a second, 1 to 15 (ST's 8 x 8 span), cycled at `CYCLE_HZ` and under.
fn mode_of(rate: u64, hz: u64) -> Mode {
    if rate == 0 {
        Mode::Ready
    } else if rate & 0x80 != 0 {
        // WHY the floor: a byte of G#80 alone names no period; a second is the least.
        Mode::Cycled(hz * (rate & 0x7F).max(1))
    } else {
        // WHY the bound: ST allows 1 to 15 Hz at 8 x 8; the byte is the caller's word.
        let r = rate.clamp(1, 15);
        if r <= CYCLE_HZ { Mode::Cycled(hz / r) } else { Mode::Live(r) }
    }
}

/// A cycle's stages, µs summed since the last line and how many: the wake, the start, the frame's wait, the stop and the sleep; said every 2^4 cycles.
static mut CYCLE_US: [u64; 6] = [0; 6];

/// Whether the session is ready (asleep until asked): a RANGE_FRAME then asks a read (`ask`).
pub fn ready() -> bool {
    live() && mode_of(RATE.load(Ordering::Acquire), 1) == Mode::Ready
}

/// The session's generation, counted at each start (2026-12-03: the Depth puck's close, sent when its held frame was answered "no session" after camtest restarted the session at another rate, closed camtest's new session): RANGE_OPEN answers it, and a RANGE_FRAME or RANGE_CLOSE naming another generation is answered `[3]` and does nothing. 0 before any session of this driver: a client naming one then is from before a restart (`[6]`).
static GEN: AtomicU64 = AtomicU64::new(0);

/// The session's period in counter ticks (a read every so often; a live session's frame, a ready one's none), for the server's idle deadline.
pub fn period() -> u64 {
    let hz = ferros_sys::freq();
    match mode_of(RATE.load(Ordering::Acquire), hz) {
        Mode::Ready => 0,
        Mode::Cycled(p) => p,
        Mode::Live(r) => hz / r,
    }
}

/// The generation of the session up (or last up).
pub fn generation() -> u8 {
    GEN.load(Ordering::Acquire) as u8
}

/// Who holds the main module's power (the `camera` switch, module 0): bit 0 the session, bit 1 a camera open. The switch goes on with the first holder and off with the last; the kernel refuses a second on (its overvoltage guard), so the switch is asked once (2026-12-03: a camera open and the ranger session share the module, Lumis's touch-to-focus).
static POWER: AtomicU64 = AtomicU64::new(0);
pub const HOLDER_SESSION: u64 = 1;
pub const HOLDER_CAMERA: u64 = 2;

/// Module 0's power taken for `who`: the switch on if nobody held it. False when the switch refused.
pub fn power_take(g: u64, who: u64) -> bool {
    let was = POWER.load(Ordering::Acquire);
    if was == 0 && !ferros_sys::power_arg(cap(g, S_POWER), true, 0) {
        return false;
    }
    POWER.store(was | who, Ordering::Release);
    true
}

/// Whether `who` holds module 0's power now.
pub fn holds(who: u64) -> bool {
    POWER.load(Ordering::Acquire) & who != 0
}

/// Module 0's power given back by `who`: the switch off once nobody holds it (tried four times as `close` does: the switch can be refused from a worker core). Whether the switch went off, or stays on for the other holder.
pub fn power_give(g: u64, who: u64) -> bool {
    let left = POWER.load(Ordering::Acquire) & !who;
    POWER.store(left, Ordering::Release);
    if left != 0 {
        return true;
    }
    for _ in 0..4 {
        if ferros_sys::power(cap(g, S_POWER), false) {
            return true;
        }
    }
    false
}

/// Whether the ranger's four inputs are in the vault (or the spawn's): asked by RANGE_OPEN before a session is started, so a device that holds none (a fresh install: nothing puts them there, docs/CAMERA.md "The laser ranger") is answered `[4]` at once, with no thread, no power and no session to fail.
pub fn inputs_held(g: u64) -> bool {
    super::has(g, b"tof.fw") && super::has(g, b"tof.config") && super::has(g, b"tof.xtalk") && super::has(g, b"tof.nvm")
}

/// RANGE_OPEN: the session started (its thread spawned) in the mode `hz` names, with `integration`, unless one runs or boots already: then its mode changed in place, the session and its generation kept. False when a thread could not be started.
pub fn open(g: u64, hz: u8, integration: u8) -> bool {
    let rate_changed = RATE.swap(hz as u64, Ordering::AcqRel) != hz as u64;
    let integration_changed = INTEGRATION.swap(integration as u64 * 4, Ordering::AcqRel) != integration as u64 * 4;
    let changed = rate_changed || integration_changed;
    match STATE.load(Ordering::Acquire) {
        BOOTING | RANGING => {
            if changed {
                CHANGE.store(true, Ordering::Release);
                ring();
            }
            true
        }
        _ => {
            STOP.store(false, Ordering::Release);
            CHANGE.store(false, Ordering::Release);
            ASK.store(false, Ordering::Release);
            SEQ.store(0, Ordering::Release);
            // WHY the wrap: the generation is a byte on the wire, and 0 is "none named".
            GEN.store((GEN.load(Ordering::Acquire) % 255) + 1, Ordering::Release);
            STATE.store(BOOTING, Ordering::Release);
            if ferros_sys::thread_spawn(session, unsafe { &mut *(&raw mut STACK) }, g) == ferros_sys::ERR {
                STATE.store(FAILED, Ordering::Release);
                return false;
            }
            true
        }
    }
}

/// A read asked of a ready session (RANGE_FRAME): one cycle, its frame published, the server rung as any frame rings it.
pub fn ask() {
    ASK.store(true, Ordering::Release);
    ring();
}

/// The session thread woken (a stop, a change, an ask).
fn ring() {
    BELL.fetch_add(1, Ordering::SeqCst);
    ferros_sys::wake(&BELL, 1);
}

/// RANGE_CLOSE, its opener gone, or a camera's open of another module: the session asked to stop, and waited for until the thread has given the power back (its state off or failed). WHY a deadline: a ranger stuck on the bus must not hold a camera's open forever; past 2^2 s the open goes ahead and the switch's own guard decides.
pub fn close_and_wait() {
    STOP.store(true, Ordering::Release);
    ring();
    let until = ferros_sys::now() + (ferros_sys::freq() << 2);
    while matches!(STATE.load(Ordering::Acquire), BOOTING | RANGING) && ferros_sys::now() < until {
        ferros_sys::wait(&STATE, STATE.load(Ordering::Acquire), until);
    }
}

/// Whether a session is up (booting or ranging).
pub fn live() -> bool {
    matches!(STATE.load(Ordering::Acquire), BOOTING | RANGING)
}

/// The newest frame, if one past `after` has landed: its count and bytes.
pub fn latest(after: u64) -> Option<(u64, [u8; FRAME_BYTES])> {
    loop {
        let n = SEQ.load(Ordering::Acquire);
        if n <= after {
            return None;
        }
        let b = unsafe { *(&raw const LATEST) };
        if SEQ.load(Ordering::Acquire) == n {
            return Some((n, b));
        }
    }
}

/// A frame published as the newest (`LATEST`, then `SEQ`), the server rung.
fn publish(f: &Frame) {
    let b = unsafe { &mut *(&raw mut LATEST) };
    b[0] = f.temp as u8;
    b[1] = f.zones as u8;
    for z in 0..ZONES {
        b[2 + 8 * z..4 + 8 * z].copy_from_slice(&f.mm[z].to_le_bytes());
        b[4 + 8 * z] = f.status[z];
        b[5 + 8 * z..7 + 8 * z].copy_from_slice(&f.sigma[z].to_le_bytes());
        b[7 + 8 * z] = f.reflectance[z];
        b[8 + 8 * z..10 + 8 * z].copy_from_slice(&f.signal[z].to_le_bytes());
    }
    SEQ.fetch_add(1, Ordering::Release);
    super::door_ring();
    unsafe {
        let h = &mut *(&raw mut STATUSES);
        for z in 0..f.zones {
            h[(f.status[z] as usize).min(15)] += 1;
        }
        STATUS_FRAMES += 1;
        if STATUS_FRAMES == 1 << 6 {
            let mut l = super::Line { b: [0; 256], n: 0 };
            let _ = write!(l, "camera: ranging: the zones' statuses over A#64 frames (ST's code: count; 15 is none):");
            for (k, n) in h.iter().enumerate() {
                if *n != 0 {
                    let _ = write!(l, " {k}: A#{n}");
                }
            }
            let _ = write!(l, "\n");
            ferros_sys::console_flash(STATUS_GRANTS.load(Ordering::Relaxed), &l.b[..l.n]);
            *h = [0; 16];
            STATUS_FRAMES = 0;
        }
    }
}
static STATUS_GRANTS: AtomicU64 = AtomicU64::new(0);

pub fn said(g: u64, s: &str) {
    ferros_sys::console_flash(g, s.as_bytes());
}

fn end(state: u64) -> ! {
    STATE.store(state, Ordering::Release);
    ferros_sys::wake(&STATE, 1);
    super::door_ring();
    ferros_sys::thread_exit(0)
}

/// One cycle thru sleep: the chip woken, the ranging started, its one frame taken and published, the ranging stopped, the chip asleep again; the stages' times kept for the line every 2^4 cycles.
fn cycle(g: u64, t: &mut Tof, hz: u64) -> Result<(), &'static str> {
    let c0 = ferros_sys::now();
    t.wake()?;
    let c1 = ferros_sys::now();
    t.start()?;
    let c2 = ferros_sys::now();
    // WHY a deadline: a frame that never comes must not hold the cycle; the chip's own period bounds it.
    let until = c2 + (hz << 1);
    let mut ready = false;
    while ferros_sys::now() < until {
        if t.ready()? {
            ready = true;
            break;
        }
        ferros_sys::sleep_until(ferros_sys::now() + (hz >> 8));
    }
    if !ready {
        return Err("no frame in 2 s of a cycle");
    }
    let f = t.frame()?;
    publish(&f);
    let c3 = ferros_sys::now();
    t.stop()?;
    t.sleep()?;
    let c4 = ferros_sys::now();
    unsafe {
        let u = &mut *(&raw mut CYCLE_US);
        for (k, (a, b)) in [(c0, c1), (c1, c2), (c2, c3), (c3, c4)].iter().enumerate() {
            u[k] += (b - a) * 1_000_000 / hz;
        }
        u[5] += 1;
        if u[5] == 1 << 4 {
            let mut l = super::Line { b: [0; 256], n: 0 };
            let _ = write!(l, "camera: ranging: a cycle, us each of A#{}: wake A#{}, start A#{}, the frame A#{}, stop and sleep A#{}\n", u[5], u[0] / u[5], u[1] / u[5], u[2] / u[5], u[3] / u[5]);
            ferros_sys::console_flash(g, &l.b[..l.n]);
            *u = [0; 6];
        }
    }
    Ok(())
}

/// The mode taken (at the boot, and at each change in place): the chip's rate and integration set for it, the ranging started for a live mode, the chip asleep for the others. The ranging must be stopped when this is called.
fn take_mode(g: u64, t: &mut Tof, hz: u64, t0: u64) -> Result<Mode, &'static str> {
    let mode = mode_of(RATE.load(Ordering::Acquire), hz);
    let chip_hz = match mode {
        Mode::Live(r) => r as u8,
        _ => CYCLE_CHIP_HZ,
    };
    t.rate(chip_hz)?;
    // The integration asked for, within the frame's period less ST's overhead, over the four windows an 8 x 8 frame integrates in (320 ms asked at 3 Hz gave frames 1.3 s apart, 2026-12-03); ST's default otherwise. WHY the bound: the byte is the caller's word; past the period the chip would slow its rate.
    let integration = INTEGRATION.load(Ordering::Acquire);
    if integration != 0 {
        t.integration(integration.min((1000 / chip_hz as u64 - 8) >> 2).max(2) as u32)?;
    }
    match mode {
        Mode::Live(_) => t.start()?,
        _ => t.sleep()?,
    }
    let mut l = super::Line { b: [0; 256], n: 0 };
    let _ = match mode {
        Mode::Ready => write!(l, "camera: ranging: ready, asleep until asked, at A#{} ms\n", ferros_sys::us_since(t0) / 1000),
        Mode::Cycled(p) => write!(l, "camera: ranging: a read every A#{} ms, each a cycle thru sleep, at A#{} ms\n", p * 1000 / hz, ferros_sys::us_since(t0) / 1000),
        Mode::Live(r) => write!(l, "camera: ranging: live at A#{r} a second, at A#{} ms\n", ferros_sys::us_since(t0) / 1000),
    };
    ferros_sys::console_flash(g, &l.b[..l.n]);
    Ok(mode)
}

/// The session's thread: the main module's power taken (the switch, unless a camera open holds it), the ranger booted at 8 x 8, then its mode: ready (asleep until a RANGE_FRAME asks a read), cycled (a read every period, each thru sleep) or live (continuous, each frame published); the mode changed in place when RANGE_OPEN asks another; until asked to stop, then the ranger stopped and the power given back.
extern "C" fn session(g: u64) -> ! {
    STATUS_GRANTS.store(g, Ordering::Relaxed);
    let mut fw = alloc::vec![0u8; FW];
    let (mut config, mut xtalk, mut nvm) = ([0u8; 1 << 10], [0u8; 1 << 10], [0u8; 1 << 6]);
    let inputs = (super::get(g, b"tof.fw", &mut fw).map(|v| v.len()), super::get(g, b"tof.config", &mut config).map(|v| v.len()), super::get(g, b"tof.xtalk", &mut xtalk).map(|v| v.len()), super::get(g, b"tof.nvm", &mut nvm).map(|v| v.len()));
    let (Some(nf), Some(nc), Some(nx), Some(nn)) = inputs else {
        said(g, "camera: ranging: an input is missing from the vault (cam.tof.fw, .config, .xtalk, .nvm)\n");
        end(FAILED);
    };
    let Some(c) = cams::by_id(0) else { end(FAILED) };
    if !power_take(g, HOLDER_SESSION) {
        said(g, "camera: ranging: the switch refused on\n");
        end(FAILED);
    }
    let bus = Bus::ranger(g, c);
    let mut t = Tof::on(&bus);
    let t0 = ferros_sys::now();
    let hz = ferros_sys::freq();
    let run = (|| -> Result<(), &'static str> {
        t.init(g, &fw[..nf], &config[..nc], &xtalk[..nx], &nvm[..nn])?;
        t.resolution(64)?;
        let mut l = super::Line { b: [0; 256], n: 0 };
        let _ = write!(l, "camera: ranging: booted, 8 x 8, in A#{} ms\n", ferros_sys::us_since(t0) / 1000);
        ferros_sys::console_flash(g, &l.b[..l.n]);
        let mut mode = take_mode(g, &mut t, hz, t0)?;
        STATE.store(RANGING, Ordering::Release);
        // The first read at once (a slow cycle's first read a period after the boot, 2026-12-03, outran the server's idle deadline and the session was stopped unread).
        let mut landed = 0u64;
        loop {
            if STOP.load(Ordering::Acquire) {
                break;
            }
            if CHANGE.swap(false, Ordering::AcqRel) {
                if let Mode::Live(_) = mode {
                    t.stop()?;
                } else {
                    t.wake()?;
                }
                mode = take_mode(g, &mut t, hz, t0)?;
                landed = 0;
            }
            match mode {
                Mode::Ready => {
                    if ASK.swap(false, Ordering::AcqRel) {
                        cycle(g, &mut t, hz)?;
                    } else {
                        ferros_sys::wait(&BELL, BELL.load(Ordering::Acquire), 0);
                    }
                }
                Mode::Cycled(period) => {
                    let due = landed + period;
                    if landed != 0 && ferros_sys::now() < due {
                        // Asleep until the read is due, or the bell (a stop, a change, an ask: an ask brings the read forward).
                        ferros_sys::wait(&BELL, BELL.load(Ordering::Acquire), due);
                        if ferros_sys::now() < due && !ASK.swap(false, Ordering::AcqRel) {
                            continue;
                        }
                    }
                    cycle(g, &mut t, hz)?;
                    landed = ferros_sys::now();
                }
                Mode::Live(r) => {
                    // The next frame is due a period after the last landed: asleep until a 2^-5 s before it, then asked every 2^-7 s (the ranger's interrupt line is not wired here; 2026-12-03, asked every 2^-6 s thruout, the session's bus reads were 8 a frame).
                    let due = landed + hz / r - (hz >> 5);
                    if landed != 0 && ferros_sys::now() < due {
                        ferros_sys::wait(&BELL, BELL.load(Ordering::Acquire), due);
                        continue;
                    }
                    if !t.ready()? {
                        ferros_sys::sleep_until(ferros_sys::now() + (hz >> 7));
                        continue;
                    }
                    landed = ferros_sys::now();
                    let f = t.frame()?;
                    publish(&f);
                }
            }
        }
        match mode {
            Mode::Live(_) => t.stop(),
            _ => t.wake(),
        }
    })();
    let state = match run {
        Ok(()) => OFF,
        Err(why) => {
            let mut l = super::Line { b: [0; 256], n: 0 };
            let _ = write!(l, "camera: ranging: {why}\n");
            ferros_sys::console_flash(g, &l.b[..l.n]);
            FAILED
        }
    };
    power_give(g, HOLDER_SESSION);
    end(state)
}
