//! A polled master for the Exynos USI-v2 HS-I2C controllers (soc/gs i2c-exynos5.c, auto mode), enough for register reads and writes on the PMIC-side buses. PMIC.md has the register map and the measured bring-up state.
//!
//! hsi2c_11 (G#10CB_0000) fronts the MAX77759 battery gauge at target G#36; the bootloader leaves it configured (USI mode 4, mux/gates on, 400 kHz timing for its 400 MHz clock, AUTO_MODE set), so nothing here touches clocks or pins: `up()` checks those signs and refuses if any is missing.

use core::ptr::{read_volatile, write_volatile};

pub const HSI2C_11: usize = 0x10CB_0000;
/// komodo's bus for its port controller (max77759tcpc at G#25), charger and gauge: hsi2c 6 in its device tree (`hsi2c@108D0000`).
pub const KOMODO_HSI2C_6: usize = 0x108D_0000;

/// The bus the Type-C port controller answers on: husky's and akita's hsi2c 11, komodo's hsi2c 6. The charger and the gauge name their own bus by board (`charger::bus`, `gauge::bus`): komodo's are the MAX77779's on its hsi2c 6.
pub fn tcpc_bus() -> usize {
    if crate::board::komodo() { KOMODO_HSI2C_6 } else { HSI2C_11 }
}
const SYSREG_PERIC1_USI11: usize = 0x10C2_100C;

const CTL: usize = 0x00;
const FIFO_CTL: usize = 0x04;
const INT_ENABLE: usize = 0x20;
const INT_STATUS: usize = 0x24;
const FIFO_STATUS: usize = 0x30;
const TX_DATA: usize = 0x34;
const RX_DATA: usize = 0x38;
const CONF: usize = 0x40;
const AUTO_CONF: usize = 0x44;
const TRANS_STATUS: usize = 0x50;
const TIMING_FS1: usize = 0x60;
const TIMING_FS2: usize = 0x64;
const TIMING_FS3: usize = 0x68;
const TRAILING_CTL: usize = 0x08;
const TIMEOUT: usize = 0x48;
const ADDR: usize = 0x70;
const USI_CON: usize = 0xC4;

const CTL_MASTER: u32 = 1 << 3;
const CTL_RXCHON: u32 = 1 << 6;
const CTL_TXCHON: u32 = 1 << 7;
const INT_TRANSFER_DONE: u32 = 1 << 7;
const INT_ERRORS: u32 = 0xF << 8;
const INT_NODEV: u32 = 1 << 10;
const FIFO_TX_EMPTY: u32 = 1 << 8;
const FIFO_RX_EMPTY: u32 = 1 << 24;
const CONF_AUTO_MODE: u32 = 1 << 31;
/// TIMEOUT's enable (bit 31): on out of reset, off for auto mode to complete a transfer (`bring_up`).
const TIMEOUT_EN: u32 = 1 << 31;
const AUTO_READ: u32 = 1 << 16;
const AUTO_STOP_AFTER_TRANS: u32 = 1 << 17;
const AUTO_MASTER_RUN: u32 = 1 << 31;
const TRANS_MASTER_BUSY: u32 = 1 << 17;
const ADDR_MASTER_ID_7: u32 = 7 << 24;

/// Polls per wait, at a few MMIO reads each: ~2^16 is tens of milliseconds, far past a 400 kHz byte.
const WAIT_POLLS: u32 = 1 << 16;

fn rd(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}

/// Error codes: G#1 controller not brought up, G#2 master busy before the transfer, G#4 no device (NACK on the address), G#8 bus error bits, G#10 timed out waiting for transfer done, G#20 the read returned nothing, G#40 the gauge names no design capacity (`gauge::share`).
pub const E_NOT_UP: u32 = 1;
pub const E_BUSY: u32 = 2;
pub const E_NODEV: u32 = 4;
pub const E_BUS: u32 = 8;
pub const E_TIMEOUT: u32 = 0x10;
pub const E_EMPTY: u32 = 0x20;

/// Whether the bootloader (or Linux before a handoff) left the controller running: USI in I2C mode, not in USI reset, auto mode on, a clock divider programmed, master idle.
pub fn up(base: usize) -> bool {
    // komodo: USI11 is not an I2C bus there (hsi2c@10CB0000 is disabled in its device tree), and a read of PERIC1's system words reset the device at once (2026-12-15: the clock words alone read back, the same run with the four system words did not come back, and the first gauge read thru this test did the same).
    // So on komodo that bus is refused, and another is judged by its controller's own signs with no system word read.
    if crate::board::komodo() {
        return base != HSI2C_11 && rd(base + USI_CON) & 1 == 0 && rd(base + CONF) & CONF_AUTO_MODE != 0 && (rd(base + TIMING_FS3) >> 16) & 0xFF != 0 && rd(base + TRANS_STATUS) & TRANS_MASTER_BUSY == 0;
    }
    rd(SYSREG_PERIC1_USI11) & 7 == 4
        && rd(base + USI_CON) & 1 == 0
        && rd(base + CONF) & CONF_AUTO_MODE != 0
        && (rd(base + TIMING_FS3) >> 16) & 0xFF != 0
        && rd(base + TRANS_STATUS) & TRANS_MASTER_BUSY == 0
}

fn wait_done(base: usize) -> Result<(), u32> {
    for _ in 0..WAIT_POLLS {
        let st = rd(base + INT_STATUS);
        if st & INT_NODEV != 0 {
            wr(base + INT_STATUS, st);
            return Err(E_NODEV);
        }
        if st & INT_ERRORS != 0 {
            wr(base + INT_STATUS, st);
            return Err(E_BUS);
        }
        if st & INT_TRANSFER_DONE != 0 {
            wr(base + INT_STATUS, st);
            return Ok(());
        }
    }
    Err(E_TIMEOUT)
}

/// One auto-mode transfer: `tx` bytes written to `target`, or `rx.len()` bytes read from it (one or the other per call), with STOP after it unless `hold` keeps the bus for a following read.
fn transfer(base: usize, target: u8, tx: &[u8], rx: &mut [u8], hold: bool) -> Result<(), u32> {
    // komodo: as `up` says, husky's bus is not one of its.
    if crate::board::komodo() && base == HSI2C_11 {
        return Err(E_NOT_UP);
    }
    // The previous transfer's STOP can still be on the wire when the next one is asked for (measured 2026-10-19 on the camera-PMIC bus: back-to-back reads failed busy with TRANS_STATUS G#A000D); wait it out rather than fail.
    let mut idle = false;
    for _ in 0..WAIT_POLLS {
        if rd(base + TRANS_STATUS) & TRANS_MASTER_BUSY == 0 {
            idle = true;
            break;
        }
    }
    if !idle {
        return Err(E_BUSY);
    }
    let read = !rx.is_empty();
    let len = if read { rx.len() } else { tx.len() } as u32;
    // The driver's FIFO settings: TX trigger 1 / RX trigger 2 with the FIFOs enabled, then the channel direction.
    wr(base + FIFO_CTL, if read { 0x0002_0023 } else { 0x0001_0013 });
    wr(base + CTL, CTL_MASTER | if read { CTL_RXCHON } else { CTL_TXCHON });
    wr(base + INT_STATUS, rd(base + INT_STATUS));
    wr(base + ADDR, ADDR_MASTER_ID_7 | (target as u32) << 10);
    // Done plus the error sources: without them enabled their status bits never latch, and a NACK looks like a hang (measured 2026-10-19 on the camera-PMIC bus: INT_STATUS G#401 once G#F81 was enabled, i.e. no-device).
    wr(base + INT_ENABLE, INT_TRANSFER_DONE | INT_ERRORS);
    let mut auto = len | if read { AUTO_READ } else { 0 } | if hold { 0 } else { AUTO_STOP_AFTER_TRANS };
    wr(base + AUTO_CONF, auto);
    auto |= AUTO_MASTER_RUN;
    wr(base + AUTO_CONF, auto);
    if read {
        wait_done(base)?;
        for b in rx.iter_mut() {
            if rd(base + FIFO_STATUS) & FIFO_RX_EMPTY != 0 {
                return Err(E_EMPTY);
            }
            *b = rd(base + RX_DATA) as u8;
        }
    } else {
        // Feed the TX FIFO as it drains (64 deep; kept under 48), watching for a NACK or bus error, so a write of any length works — a camera sensor's settings upload is one 6.5 KB transfer. Short writes never wait.
        for &b in tx {
            let mut room = false;
            for _ in 0..WAIT_POLLS {
                if rd(base + FIFO_STATUS) & 0x7F < 48 {
                    room = true;
                    break;
                }
                let st = rd(base + INT_STATUS);
                if st & INT_NODEV != 0 {
                    wr(base + INT_STATUS, st);
                    return Err(E_NODEV);
                }
                if st & INT_ERRORS != 0 {
                    wr(base + INT_STATUS, st);
                    return Err(E_BUS);
                }
            }
            if !room {
                return Err(E_TIMEOUT);
            }
            wr(base + TX_DATA, b as u32);
        }
        wait_done(base)?;
        for _ in 0..WAIT_POLLS {
            if rd(base + FIFO_STATUS) & FIFO_TX_EMPTY != 0 {
                break;
            }
        }
    }
    Ok(())
}

/// A 16-bit little-endian register read (SMBus read-word): the register byte written without STOP, then two bytes read.
pub fn read_word(base: usize, target: u8, reg: u8) -> Result<u16, u32> {
    if !up(base) {
        return Err(E_NOT_UP);
    }
    transfer(base, target, &[reg], &mut [], true)?;
    let mut v = [0u8; 2];
    transfer(base, target, &[], &mut v, false)?;
    Ok(u16::from_le_bytes(v))
}

/// An 8-bit register read: the register byte without STOP, then one byte.
pub fn read_byte(base: usize, target: u8, reg: u8) -> Result<u8, u32> {
    if !up(base) {
        return Err(E_NOT_UP);
    }
    transfer(base, target, &[reg], &mut [], true)?;
    let mut v = [0u8; 1];
    transfer(base, target, &[], &mut v, false)?;
    Ok(v[0])
}

/// An 8-bit register write: register byte and value in one transfer with STOP.
pub fn write_byte(base: usize, target: u8, reg: u8, val: u8) -> Result<(), u32> {
    if !up(base) {
        return Err(E_NOT_UP);
    }
    transfer(base, target, &[reg, val], &mut [], false)
}

/// The charger at G#69 (husky's and akita's MAX77759 on hsi2c 11, komodo's MAX77779 on its hsi2c 6; `bus`, `reg`): its MODE field (CHG_CNFG_00 [3:0]; 5 = charger + buck on, 4 = buck only, 0 = all off). With the buck off the system runs from the battery while USB data carries on, so the gauge's current is the system's draw: how display power gets measured on a tethered phone.
pub mod charger {
    pub const TARGET: u8 = 0x69;
    /// The charger's bus by board: komodo's MAX77779 answers at the same target on its hsi2c 6 (its device tree's `max77779chrg@69`).
    fn bus() -> usize {
        if crate::board::komodo() { super::KOMODO_HSI2C_6 } else { super::HSI2C_11 }
    }
    /// A setting's register on this board's charger: the MAX77779 keeps CHG_CNFG_00 to 12 three numbers above the MAX77759's (Google's register list, bms max77779_regs: CHG_CNFG_00 G#BC), with the fields this module writes laid out and coded the same (MODE, FCHGTIME, CHGCC, CHG_CV_PRM, CHGPROT, CHGIN_ILIM with NO_AUTOIBUS, CHGINSEL; bms max77779_charger.c).
    fn reg(r: u8) -> u8 {
        if crate::board::komodo() { r + 3 } else { r }
    }
    pub const CHG_CNFG_00: u8 = 0xB9;
    pub const MODE_MASK: u8 = 0x0F;

    pub fn mode() -> Result<u8, u32> {
        super::read_byte(bus(), TARGET, reg(CHG_CNFG_00))
    }

    /// Writes MODE and leaves the other bits; returns the previous register value for the restore.
    pub fn set_mode(mode: u8) -> Result<u8, u32> {
        let prev = mode_raw()?;
        super::write_byte(bus(), TARGET, reg(CHG_CNFG_00), (prev & !MODE_MASK) | (mode & MODE_MASK))?;
        Ok(prev)
    }

    fn mode_raw() -> Result<u8, u32> {
        super::read_byte(bus(), TARGET, reg(CHG_CNFG_00))
    }

    pub fn restore(raw: u8) -> Result<(), u32> {
        super::write_byte(bus(), TARGET, reg(CHG_CNFG_00), raw)
    }

    /// CHG_CNFG_12: CHGINSEL (bit 5) selects the wired input at all; cleared, the CHGIN path is open regardless of MODE. The stronger "battery only" for a measurement (2026-10-17: MODE 0 alone read 40 % less system current than the day before at the same screen, so something still fed the system from USB).
    pub const CHG_CNFG_12: u8 = 0xC5;
    pub const CHGINSEL: u8 = 1 << 5;

    pub fn input_select(sel: bool) -> Result<u8, u32> {
        let prev = super::read_byte(bus(), TARGET, reg(CHG_CNFG_12))?;
        super::write_byte(bus(), TARGET, reg(CHG_CNFG_12), if sel { prev | CHGINSEL } else { prev & !CHGINSEL })?;
        Ok(prev)
    }

    pub fn restore_input(raw: u8) -> Result<(), u32> {
        super::write_byte(bus(), TARGET, reg(CHG_CNFG_12), raw)
    }

    /// CHG_CNFG_01: FCHGTIME [2:0] is the fast-charge safety timer, 0 = off; the bootloader leaves the reset value G#99 (timer on).
    pub const CHG_CNFG_01: u8 = 0xBA;
    pub const FCHGTIME_MASK: u8 = 0x07;
    /// CHG_CNFG_06: CHGPROT [3:2], 3 = the protected registers open; the bootloader leaves G#0C (open).
    pub const CHG_CNFG_06: u8 = 0xBF;

    /// The fast-charge safety timer off (owner, 2026-11-24: "Turn the safety timer off, yes."), the same plain read-modify-write Android's driver makes at probe (bms max77759_charger.c, "disable fast charge safety timer"), CHGPROT left as found as Android leaves it there.
    /// Left on, it ends a slow charge in a timer fault: the Pro on the dev box's 500 mA sat at 88 % with CHG_DTLS 6 (docs/CHARGING.md).
    /// One try: returns CHG_CNFG_01 before and after the write, and CHG_CNFG_06, for the boot's log line.
    pub fn safety_timer_off() -> Result<(u8, u8, u8), u32> {
        let before = super::read_byte(bus(), TARGET, reg(CHG_CNFG_01))?;
        if before & FCHGTIME_MASK != 0 {
            super::write_byte(bus(), TARGET, reg(CHG_CNFG_01), before & !FCHGTIME_MASK)?;
        }
        let after = super::read_byte(bus(), TARGET, reg(CHG_CNFG_01))?;
        let prot = super::read_byte(bus(), TARGET, reg(CHG_CNFG_06))?;
        Ok((before, after, prot))
    }

    /// CHG_CNFG_04: CHG_CV_PRM [5:0], the charge voltage, 4.000 V + 10 mV a code up to G#32 (4.50 V); bits 7:6 spare, kept as found (bms max77759_charger.c `max77759_set_regulation_voltage`).
    pub const CHG_CNFG_04: u8 = 0xBD;
    pub const CV_MASK: u8 = 0x3F;

    /// The charge voltage, mV (4000 to 4500 in 10 mV steps; the caller checks the range), written as Android's driver writes it: a read-modify-write of CHG_CV_PRM, CHGPROT left as found.
    /// One try: returns the voltage read back, mV.
    pub fn set_cv(mv: u32) -> Result<u32, u32> {
        let was = super::read_byte(bus(), TARGET, reg(CHG_CNFG_04))?;
        let code = ((mv - 4000) / 10) as u8 & CV_MASK;
        if was & CV_MASK != code {
            super::write_byte(bus(), TARGET, reg(CHG_CNFG_04), (was & !CV_MASK) | code)?;
        }
        cv()
    }

    /// CHG_CNFG_02: CHGCC [5:0], the fast-charge current (codes in ferros_charge `chgcc_code`); bits 7:6 kept as found.
    pub const CHG_CNFG_02: u8 = 0xBB;
    pub const CC_MASK: u8 = 0x3F;

    /// The fast-charge current, mA, as Android's driver writes it: a read-modify-write of CHGCC.
    /// One try: returns the current read back, mA.
    pub fn set_cc(ma: u32) -> Result<u32, u32> {
        let was = super::read_byte(bus(), TARGET, reg(CHG_CNFG_02))?;
        let code = ferros_charge::chgcc_code(ma) & CC_MASK;
        if was & CC_MASK != code {
            super::write_byte(bus(), TARGET, reg(CHG_CNFG_02), (was & !CC_MASK) | code)?;
        }
        Ok(ferros_charge::chgcc_ma(super::read_byte(bus(), TARGET, reg(CHG_CNFG_02))? & CC_MASK))
    }

    /// CHG_CNFG_09: CHGIN_ILIM [6:0], the USB input's current limit, and NO_AUTOIBUS [7], set so the chip does not put its own limit back (Android always sets it; docs/CHARGING.md, bms max77759_charger.c :1482-1535).
    pub const CHG_CNFG_09: u8 = 0xC2;
    /// The input limit as wide as Type-C gives at 5 V without a contract, 3 A: code 4 + (3000 - 125) / 25 = 119, with NO_AUTOIBUS.
    /// The chip's reset value is 500 mA, which the device outdraws with its panel on (the Pro, 2026-12-13: the cell at -212 mA on the cable; owner: "a half an amp is a no-go. We need MAX!").
    /// What keeps a weak source up is the chip's own input voltage loop (VCHGIN_REG, 4.6 V): it takes less than the limit where the source sags, and says so (AICL_OK clear).
    pub const ILIM_3A: u8 = 0x80 | 119;

    /// The USB input limit set to 3 A ([`ILIM_3A`]).
    /// One try: returns the register as found and as read back.
    pub fn input_limit_wide() -> Result<(u8, u8), u32> {
        let was = super::read_byte(bus(), TARGET, reg(CHG_CNFG_09))?;
        if was != ILIM_3A {
            super::write_byte(bus(), TARGET, reg(CHG_CNFG_09), ILIM_3A)?;
        }
        Ok((was, super::read_byte(bus(), TARGET, reg(CHG_CNFG_09))?))
    }

    /// The charge voltage the charger holds now, mV: codes past G#32 are not a voltage in the 10 mV range (G#38 and G#39 are 3.8 and 3.9 V), read as such.
    pub fn cv() -> Result<u32, u32> {
        let code = (super::read_byte(bus(), TARGET, reg(CHG_CNFG_04))? & CV_MASK) as u32;
        Ok(match code {
            0x38 => 3800,
            0x39 => 3900,
            _ => 4000 + code * 10,
        })
    }
}

/// The fuel gauge (PMIC.md): one sample of what matters for power profiling. husky's and akita's is the MAX77759's on hsi2c 11; komodo's is the MAX77779's on its hsi2c 6, the same target and the same units (its device tree's sense resistor is the same 5 mOhm), six of its words at other numbers (`reg`).
pub mod gauge {
    /// The gauge's bus by board.
    fn bus() -> usize {
        if crate::board::komodo() { super::KOMODO_HSI2C_6 } else { super::HSI2C_11 }
    }
    /// A word's number on this board's gauge: the MAX77779's from Google's register list (bms max77779_v20240115_regs.h: RepCap G#06, RepSOC G#07, VCell G#1A, Temp G#1B, Current G#1C, AvgCurrent G#1D; AvgVCell and QH where the MAX77759 has them).
    fn reg(r: u8) -> u8 {
        if !crate::board::komodo() {
            return r;
        }
        match r {
            REP_SOC => 0x07,
            REP_CAP => 0x06,
            VCELL => 0x1A,
            TEMP => 0x1B,
            CURRENT => 0x1C,
            AVG_CURRENT => 0x1D,
            r => r,
        }
    }
    pub const TARGET: u8 = 0x36;
    pub const REP_SOC: u8 = 0x06;
    pub const TEMP: u8 = 0x08;
    pub const VCELL: u8 = 0x09;
    pub const CURRENT: u8 = 0x0A;
    pub const AVG_CURRENT: u8 = 0x0B;
    pub const AVG_VCELL: u8 = 0x19;

    pub struct Sample {
        /// Per cent of the cell's design capacity (`share`); on komodo still RepSOC's high byte.
        pub soc: u8,
        /// Hundredths of a degree C.
        pub temp_cc: i32,
        /// Microvolts, 78.125 µV per LSB.
        pub vcell_uv: u32,
        /// Microamps, 312.5 µA per LSB with the 5 mΩ sense and 781.25 with komodo's 2 mΩ (`sense_div`); positive = charging.
        pub current_ua: i32,
        pub avg_current_ua: i32,
        pub avg_vcell_uv: u32,
        /// The six words as the gauge answered them, in the order read: RepSOC, Temp, VCell, Current, AvgCurrent, AvgVCell (sources.rs measures them; nothing else reads this).
        pub raw: [u16; 6],
    }

    /// What a current count's 3125 µA is divided by: 10 with the 5 mΩ sense resistor (1.5625 µV / R a count), 4 with komodo's 2 mΩ.
    /// Measured on komodo under Android, 2026-12-26: Current G#1FA with current_now 395312 µA and AvgCurrent G#71 with current_avg 88281 µA, both 781.25 µA a count; FullCapNom G#6CF with a full charge of 4357500 µAh, 2.5 mAh a count.
    /// Until this, every komodo current ferros showed was 2.5 times too small.
    pub fn sense_div() -> i32 {
        if crate::board::komodo() { 4 } else { 10 }
    }

    /// RepCap (5 µVh / R a count: 1 mAh at the 5 mΩ sense, 2.5 mAh at komodo's 2 mΩ, `sense_div`).
    pub const REP_CAP: u8 = 0x05;
    /// QH, the coulomb counter's high word (the same unit as RepCap; it counts down while discharging and wraps).
    pub const QH: u8 = 0x4D;

    /// The gauge's own integrals, for a power window's start and end (service.rs `power_poll`): RepSOC as its whole word (1/256 % a count), RepCap and QH raw.
    /// Read twice, an hour apart, they measure the drain with no sampling in between: the counter integrates every microsecond the window lasts, so nothing in ferros has to wake to take samples.
    pub fn charge() -> Result<(u16, u16, u16), u32> {
        let r = |r| super::read_word(bus(), TARGET, reg(r));
        Ok((r(REP_SOC)?, r(REP_CAP)?, r(QH)?))
    }

    /// DesignCap, the cell's capacity as the battery's model was written, in RepCap's counts (husky reads G#9CF).
    pub const DESIGN_CAP: u8 = 0x18;
    /// DesignCap as first read, 0 until then: the model's constant, so one read serves every sample.
    static DESIGN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

    /// The charge held as whole per cent of the cell's design capacity, RepCap over DesignCap, floored (owner, 2026-12-27).
    /// RepSOC is not this: it is RepCap over the gauge's own learned full (FullCapRep), which fell to two thirds of DesignCap on husky with the charge cap at 4.18 V (RepSOC G#63F6 with the cell at 4.17 V, RepCap G#6BC, FullCapRep G#68B, DesignCap G#9CF), so the cell read full at the cap.
    /// A cell holding more than its design capacity reads past A#100: the count is the gauge's, shown as it is.
    /// WHY the zero test: DesignCap is the chip's word and the divisor. A gauge that answers 0 has no model loaded, and the read fails (G#40) so the share reads unknown.
    fn share(rep_soc: u16) -> Result<u8, u32> {
        use core::sync::atomic::Ordering::Relaxed;
        // komodo's MAX77779 keeps its words at other numbers and DesignCap's place there is not checked: RepSOC as before.
        if crate::board::komodo() {
            return Ok((rep_soc >> 8) as u8);
        }
        let mut design = DESIGN.load(Relaxed);
        if design == 0 {
            design = super::read_word(bus(), TARGET, DESIGN_CAP)? as u32;
            if design == 0 {
                return Err(0x40);
            }
            DESIGN.store(design, Relaxed);
        }
        Ok((super::read_word(bus(), TARGET, REP_CAP)? as u32 * 100 / design) as u8)
    }

    pub fn sample() -> Result<Sample, u32> {
        let r = |r| super::read_word(bus(), TARGET, reg(r));
        let uv = |raw: u16| ((raw as u64) * 78125 / 1000) as u32;
        let ua = |raw: u16| (raw as i16 as i32) * 3125 / sense_div();
        // The same six reads in the same order as before the raw words were kept (2026-12-08).
        let raw = [r(REP_SOC)?, r(TEMP)?, r(VCELL)?, r(CURRENT)?, r(AVG_CURRENT)?, r(AVG_VCELL)?];
        Ok(Sample { soc: share(raw[0])?, temp_cc: (raw[1] as i16 as i32) * 100 / 256, vcell_uv: uv(raw[2]), current_ua: ua(raw[3]), avg_current_ua: ua(raw[4]), avg_vcell_uv: uv(raw[5]), raw })
    }
}

/// Bring an HS-I2C controller up from a cold boot, in the order the kernel's exynos5 driver uses (`exynos_usi_init`, `exynos5_i2c_reset`, `exynos5_i2c_set_timing`, `exynos5_i2c_init`): USI in I2C mode through its sysreg word, USI reset released, controller software reset, the three timing fields, master, trailing count, auto mode. The driver only writes FS3 [23:16] (clock divider), FS2 [7:0] (SCL high) and FS1 [23:16] (start hold) and leaves every other field at its reset value; the high and hold values here are the ones measured on hsi2c_11 at 400 kHz (PMIC.md), so a larger `fs_div` slows the bus while keeping the ratios.
pub fn bring_up(base: usize, usi_mode: usize, fs_div: u32, trailing: u32) {
    wr(usi_mode, 4);
    wr(base + USI_CON, 0);
    wr(base + CTL, rd(base + CTL) | (1 << 31));
    wr(base + CTL, rd(base + CTL) & !(1 << 31));
    wr(base + TIMING_FS3, (rd(base + TIMING_FS3) & !0x00FF_0000) | (fs_div & 0xFF) << 16);
    wr(base + TIMING_FS2, (rd(base + TIMING_FS2) & !0xFF) | 0xE0);
    wr(base + TIMING_FS1, (rd(base + TIMING_FS1) & !0x00FF_0000) | 0xF0 << 16);
    wr(base + CTL, CTL_MASTER);
    wr(base + TRAILING_CTL, trailing);
    // The transfer timeout comes out of reset enabled (TIMEOUT G#48 bit 31; reads G#800000FF cold); with it on, auto-mode transfers never complete. The kernel clears it before every message (`exynos5_i2c_xfer_msg`); hsi2c_11 worked in ferros only because the bootloader had already cleared it there (measured 2026-10-19 by diffing the two controllers' register files).
    wr(base + TIMEOUT, rd(base + TIMEOUT) & !TIMEOUT_EN);
    wr(base + CONF, rd(base + CONF) | CONF_AUTO_MODE);
}

/// `up` for any instance: the same signs, with the instance's own USI mode word, and the transfer timeout off.
/// The timeout too, since 2026-11-22: a controller's software reset turns it back on (G#800000FF), and with it on no auto-mode transfer completes; the nfc process's reset did that on the Pro (b1141) and every other sign still read ready, so the `nfc` switch skipped `bring_up` and the restarted driver failed every transfer until the bit was cleared by hand.
pub fn ready(base: usize, usi_mode: usize) -> bool {
    rd(usi_mode) & 7 == 4
        && rd(base + USI_CON) & 1 == 0
        && rd(base + CONF) & CONF_AUTO_MODE != 0
        && (rd(base + TIMING_FS3) >> 16) & 0xFF != 0
        && rd(base + TIMEOUT) & TIMEOUT_EN == 0
        && rd(base + TRANS_STATUS) & TRANS_MASTER_BUSY == 0
}

/// Write `w` to `target` with STOP, any length (the FIFO is fed as it drains; the transfer length field is 16 bits).
pub fn write_bytes(base: usize, target: u8, w: &[u8]) -> Result<(), u32> {
    transfer(base, target, w, &mut [], false)
}

/// Write `w` without STOP, then read `r.len()` bytes: a register read for devices with multi-byte register addresses.
pub fn write_read(base: usize, target: u8, w: &[u8], r: &mut [u8]) -> Result<(), u32> {
    transfer(base, target, w, &mut [], true)?;
    transfer(base, target, &[], r, false)
}

/// A bare read of `r.len()` bytes with STOP, no register address first: the probe a bus scan uses.
pub fn read_one(base: usize, target: u8, r: &mut [u8]) -> Result<(), u32> {
    transfer(base, target, &[], r, false)
}
