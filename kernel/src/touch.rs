//! The touch controller's power: an ST FTM5 on husky, a Goodix "nottingham" on akita (docs/BOARDS.md), both on the HSI0 USI2 SPI controller (docs/oracle/TOUCH.md) with the same reset line and rails (akita's AVDD at 3.0 V). The controller itself is the touch process's (payloads/touch: the ready event, the GPIO6 fix-up, the chip ID, scan mode, the events); the kernel keeps only what EL0 may not do — the SPI port's clocks and mode, the PMIC rails, the reset line — as the `touch` power switch (KERNEL-OUT.md move 1). The kernel's own bring-up and its `diag touch …` tools (up, watch, paint, map, raw, decay, gamma, info, state, off) went on 2026-11-01, once a finger had typed on the attest screen all day through the process.

use crate::acpm;
use core::ptr::{read_volatile, write_volatile};

/// Reset: gpp21-2 (`pinctrl@10C40000` bank G#40).
const GPP21: usize = 0x10C4_0040;
const RESET_PIN: u32 = 2;
/// komodo's reset: gpp1-1 (`pinctrl` bank G#20; its tree's `synaptics,reset-gpio`), active low as husky's.
/// The same pin is husky's left amplifier reset (amp.rs), so the `amp` switch is refused on komodo.
const KOMODO_GPP1: usize = 0x1084_0020;
const KOMODO_RESET_PIN: u32 = 1;

/// The two rails on S2MPG14 (s2mpg14-register.h, s2mpg14-regulator.c): bit 7 enables, [5:0] selects the voltage.
const L25M_CTRL: u32 = 0x43;
const L4M_CTRL: u32 = 0x2E;
/// 1.8 V for DVDD: (1800000 - 700000) / 25000. 3.3 V for AVDD: (3300000 - 1800000) / 25000. akita's Goodix takes its AVDD at 3.0 V (its device tree pins LDO4M at G#2D_C6C0 µV): (3000000 - 1800000) / 25000.
const L25M_1V8: u8 = 0x2C;
const L4M_3V3: u8 = 0x3C;
const L4M_3V0: u8 = 0x30;

fn rd(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}
fn spin_us(us: u64) {
    let t = crate::platform::cntpct() + crate::platform::cntfrq() / 1_000_000 * us;
    while crate::platform::cntpct() < t {}
}

fn set_reset(high: bool) {
    let (bank, pin) = if crate::board::komodo() { (KOMODO_GPP1, KOMODO_RESET_PIN) } else { (GPP21, RESET_PIN) };
    let d = rd(bank + 4);
    wr(bank + 4, if high { d | 1 << pin } else { d & !(1 << pin) });
    let c = rd(bank);
    wr(bank, (c & !(0xF << (pin * 4))) | 1 << (pin * 4));
}

/// Program a rail's voltage, then enable it, then read it back.
fn rail_on(reg: u32, vsel: u8) -> Result<u8, u32> {
    acpm::update(acpm::MAIN, acpm::T_PMIC, reg, vsel, 0x3F)?;
    acpm::update(acpm::MAIN, acpm::T_PMIC, reg, 0x80, 0x80)?;
    acpm::read(acpm::MAIN, acpm::T_PMIC, reg)
}

/// The `touch` power switch (process.rs POWERS; KERNEL-OUT.md move 1): what only the kernel may do for the touch controller, in `fts_chip_powercycle`'s order — the SPI port's clocks and mode (the HSI0 CMU, USI2's mode word), the reset line held low, DVDD, 1 ms, AVDD, 15 ms, reset high. The touch process then waits for the controller-ready event and sets it scanning (payloads/touch). Off: reset low, AVDD off, DVDD off. False when the port's clock path stays gated or a rail fails.
pub fn power(on: bool) -> bool {
    if !on {
        set_reset(false);
        let _ = acpm::update(acpm::MAIN, acpm::T_PMIC, L4M_CTRL, 0, 0x80);
        let _ = acpm::update(acpm::MAIN, acpm::T_PMIC, L25M_CTRL, 0, 0x80);
        return true;
    }
    crate::spi::TOUCH.up();
    if !crate::spi::TOUCH.clocked() {
        return false;
    }
    set_reset(false);
    // komodo (board.rs): the Synaptics S3908 in Google's order (`syna_dev_power_on`): AVDD at 3.3 V, then DVDD at 1.8 V, the reset held low 2 ms past them, reset high. The touch process waits the 50 ms after it (payloads/touch syna.rs).
    // Its rails are husky's by name in its tree (S2MPG14_LDO4 and S2MPG14_LDO25); not yet measured on the device.
    if crate::board::komodo() {
        if rail_on(L4M_CTRL, L4M_3V3).is_err() || rail_on(L25M_CTRL, L25M_1V8).is_err() {
            return false;
        }
        spin_us(1 << 11);
        set_reset(true);
        return true;
    }
    if rail_on(L25M_CTRL, L25M_1V8).is_err() {
        return false;
    }
    // akita (board.rs): the Goodix order, `brl_power_on`'s: IOVDD, 3 ms, AVDD at 3.0 V, 15 ms, reset high. The controller is the touch process's from there (its 4 ms, then the device confirm).
    let akita = crate::board::akita();
    spin_us(if akita { 3000 } else { 1000 });
    if rail_on(L4M_CTRL, if akita { L4M_3V0 } else { L4M_3V3 }).is_err() {
        return false;
    }
    spin_us(15_000);
    set_reset(true);
    true
}
