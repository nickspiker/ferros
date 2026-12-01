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
/// 4 x 4 zones, the default configuration's.
pub const ZONES: usize = 16;
/// The ranging rate asked for, Hz: 2^3.
const HZ: u8 = 1 << 3;

/// The result blocks' indices (ST's `*_IDX`, one target a zone).
const METADATA_IDX: u16 = 0x54B4;
const NB_TARGET_IDX: u16 = 0xDB84;
const DISTANCE_IDX: u16 = 0xDF44;
const STATUS_IDX: u16 = 0xE084;

/// One frame: each zone's distance (mm) and ST's target status (5 and 9 valid; 255 no target), and the die's temperature.
pub struct Frame {
    pub mm: [i16; ZONES],
    pub status: [u8; ZONES],
    pub targets: [u8; ZONES],
    pub temp: i8,
}

/// The ranger on its bus, and what a session keeps: the results' size and the frame count last read.
pub struct Tof<'a> {
    bus: &'a Bus,
    read: usize,
    count: u8,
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
        Tof { bus, read: 0, count: 255 }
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

    /// ST's `poll_for_answer`: `size` bytes at `reg` read every 10 ms until byte `pos` masked is `want`; 2 s, or the firmware's error byte (the third at 7F or over), end it. WHY a deadline: the chip's own answer time bounds it, and a chip that never answers must not hang the driver.
    fn answer(&self, size: usize, pos: usize, reg: u16, mask: u8, want: u8) -> Result<(), &'static str> {
        let mut b = [0u8; 4];
        for _ in 0..200 {
            self.rd_multi(reg, &mut b[..size])?;
            ms(10);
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
    pub fn init(&mut self, fw: &[u8], config: &[u8], xtalk: &[u8], nvm_cmd: &[u8]) -> Result<(), &'static str> {
        if fw.len() != FW || xtalk.len() != XTALK {
            return Err("the vault's firmware or crosstalk is not ST's size");
        }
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
        self.send_offset(&nvm)?;
        self.send_xtalk(xtalk)?;
        // The default configuration.
        self.wr_multi(0x2C34, config)?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)?;
        // One target a zone (ST's pipe control), continuous ranging (single range off: its word 1 as ST writes it).
        self.dci_write(0xDB80, &[1, 0, 1, 0])?;
        self.dci_write(0xD964, &1u32.to_le_bytes())?;
        // The rate (ST's `set_ranging_frequency_hz`: the variable's second byte).
        let mut f = self.dci_read(0x5458, 4)?;
        f[1] = HZ;
        self.dci_write(0x5458, &f)
    }

    /// ST's `send_offset_data` for 4 x 4: the NVM's offsets, each 4 x 4 zone the mean of its four 8 x 8 ones, behind ST's footer.
    fn send_offset(&self, nvm: &[u8; NVM_DATA]) -> Result<(), &'static str> {
        let mut t = *nvm;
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
        // ST moves the buffer down 8 bytes, its last four from the NVM's read past the offsets.
        t.copy_within(8..OFFSET + 4, 0);
        t[0x1E0..0x1E8].copy_from_slice(&[0, 0, 0, 0x0F, 0x03, 0x01, 0x01, 0xE4]);
        self.wr_multi(0x2E18, &t[..OFFSET])?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)
    }

    /// ST's `send_xtalk_data` for 4 x 4: the default crosstalk, each 4 x 4 zone the mean of its four 8 x 8 ones, with ST's 4 x 4 profile.
    fn send_xtalk(&self, xtalk: &[u8]) -> Result<(), &'static str> {
        let mut t = [0u8; XTALK];
        t.copy_from_slice(xtalk);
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
        self.wr_multi(0x2CF8, &t)?;
        self.answer(4, 1, UI_CMD_STATUS, 0xFF, 0x03)
    }

    /// ST's `start_ranging` with the outputs this reads (the mandatory three, targets detected, distance, status): the result's size worked out as the firmware will lay it out, the list and its enables sent, the session started, its size and the laser's safety checked.
    pub fn start(&mut self) -> Result<(), &'static str> {
        let mut out: [u32; 12] = [0x0000_000D, 0x54B4_00C0, 0x54C0_0040, 0x54D0_0104, 0x55D0_0404, 0xDB84_0401, 0xDBC4_0404, 0xDEC4_0402, 0xDF44_0402, 0xE044_0401, 0xE084_0401, 0xD858_08C0];
        let enables: [u32; 4] = [0x7 | 32 | 256 | 1024, 0, 0, 0xC000_0000];
        let mut size = 0usize;
        for (k, bh) in out.iter_mut().enumerate() {
            if enables[k / 32] >> (k % 32) & 1 == 0 {
                continue;
            }
            let kind = *bh & 0xF;
            if (1..0x0D).contains(&kind) {
                // Per zone: one value a zone (ST's ambient block, G#54D0 to 960 past it) or one a zone a target, which with one target a zone is the same.
                let n = ZONES;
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
        let mut f = Frame { mm: [0; ZONES], status: [255; ZONES], targets: [0; ZONES], temp: 0 };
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
                NB_TARGET_IDX => f.targets.copy_from_slice(&d[..ZONES]),
                DISTANCE_IDX => {
                    for z in 0..ZONES {
                        f.mm[z] = i16::from_le_bytes([d[2 * z], d[2 * z + 1]]) / 4;
                    }
                }
                STATUS_IDX => f.status.copy_from_slice(&d[..ZONES]),
                _ => {}
            }
            i += 4 + size;
        }
        for z in 0..ZONES {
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

    /// ST's `stop_ranging`, its MCU stopped and the bypass undone.
    pub fn stop(&mut self) -> Result<(), &'static str> {
        let mut flag = [0u8; 4];
        self.rd_multi(0x2FFC, &mut flag)?;
        if u32::from_le_bytes(flag) != 0x4FF {
            self.wr(0x7FFF, 0x00)?;
            self.wr(0x15, 0x16)?;
            self.wr(0x14, 0x01)?;
            for _ in 0..500 {
                if self.rd(0x06)? & 0x80 != 0 {
                    break;
                }
                ms(10);
            }
        }
        self.wr(0x7FFF, 0x00)?;
        self.wr(0x14, 0x00)?;
        self.wr(0x15, 0x00)?;
        self.wr(0x09, 0x04)?;
        self.wr(0x7FFF, 0x02)
    }
}
