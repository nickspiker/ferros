//! The Pro's camera modules (husky): the steps of their power-up the `camera` switch runs (camera_power.rs), from the device tree and the hv register oracle (docs/oracle/CAMERA.md).
//! The main rear camera (boitata, sensor@0) below as measured since 2026-10-19 (`power_up`); the ultrawide, the front camera and the tele from their device-tree sequences (`Module`, `power_module`, 2026-11-15; docs/CAMERA.md "The other cameras").
//!
//! Power order (`module_power_seq@0`): camera-PMIC LDO1, sub-PMIC GPIO2 (sensor enable), LDO8, sub-PMIC LDO26 and LDO12, LDO4, master-clock pin on, ToF reset, LDO5, the GPIO4 switch; then the sensor reset released and 9 ms before the first I2C.
//! The camera PMIC (SLG51002 at G#75) sits on HS-I2C USI14 (G#1098_0000); the sensor (G#3D) on HS-I2C USI1 (G#1088_0000). The sub-PMIC is reached through ACPM (acpm.rs).
//! The bring-up harness that found all of this (`diag cam …`: the probes, the PDMA runs, the viewfinder, the other three cameras' tries) went on 2026-11-14 once the driver (payloads/camera) streamed on the Pro; its record is docs/oracle/CAMERA.md, its code forge's history before that day.

use crate::acpm;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

const CMU_PERIC0: usize = 0x1080_0000;
const SYSREG_PERIC0: usize = 0x1082_1000;
const GPIO_PERIC0: usize = 0x1084_0000;
const CMU_TOP: usize = 0x2604_0000;

/// The two camera I2C controllers: base, USI mode register (sysreg_peric0 + usi-offset) and the IP / bus / reset-sync clock gates of their CMU_PERIC0 clock.
pub struct Bus {
    pub name: &'static str,
    pub base: usize,
    pub usi_mode: usize,
    pub gates: [usize; 3],
}
pub const SENSOR_BUS: Bus = Bus { name: "USI1 (sensor)", base: 0x1088_0000, usi_mode: SYSREG_PERIC0, gates: [CMU_PERIC0 + 0x2070, CMU_PERIC0 + 0x2074, CMU_PERIC0 + 0x20D0] };
pub const PMIC_BUS: Bus = Bus { name: "USI14 (camera PMIC)", base: 0x1098_0000, usi_mode: SYSREG_PERIC0 + 0x28, gates: [CMU_PERIC0 + 0x2068, CMU_PERIC0 + 0x206C, CMU_PERIC0 + 0x20CC] };


fn rd(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}

/// The camera PMIC (SLG51002) and its 16-bit, big-endian register addresses (include/linux/mfd/slg51002.h).
pub const PMIC_ADDR: u8 = 0x75;
/// The main sensor.
pub const SENSOR_ADDR: u8 = 0x3D;

/// Each PERIC0 USI's clock-source mux (cmucal-sfr.c PLL_CON0_MUX_CLKCMU_PERIC0_USIx_USI_USER): bit 4 picks CMU_TOP's PERIC0 IP clock, clear picks the 24.576 MHz oscillator. Cold boot leaves bit 4 set, and the I2C engine then never leaves START (measured 2026-10-19: registers answer on the bus clock, TRANS_STATUS state 1, TX FIFO filling, lines idle high) — the IP clock's upstream is not running. The oscillator is always on.
const USI14_MUX: usize = CMU_PERIC0 + 0x640;
const USI1_MUX: usize = CMU_PERIC0 + 0x650;

/// Clock divider on the 24.576 MHz oscillator: ÷8 gives a 325 ns timing unit and about 192 kHz SCL, twice the unit of the hsi2c_11 config the FS1/FS2 field values were measured on (160 ns at 200 MHz ÷32), so every timing ratio is kept and every interval is longer.
pub const FS_DIV: u32 = 7;

/// Set one pin's 4-bit field in a GPIO bank register.
fn pin_field(reg: usize, pin: u32, val: u32) {
    wr(reg, (rd(reg) & !(0xF << (pin * 4))) | (val & 0xF) << (pin * 4));
}

/// Mux both camera I2C buses and bring their controllers up from a cold boot. The pins follow the device tree: the PMIC bus (gpp16-0/1) to function 2 with no pull; the sensor bus (gpp2-0/1) to its "on_i2c" state, function 3 with pull-ups. No I2C device is addressed.
pub fn buses_up(rep: &mut Vec<u8>) {
    let gpp16 = GPIO_PERIC0 + 0x220;
    let gpp2 = GPIO_PERIC0 + 0x40;
    for pin in 0..2 {
        pin_field(gpp16, pin, 2);
        pin_field(gpp16 + 8, pin, 0);
        pin_field(gpp2, pin, 3);
        pin_field(gpp2 + 8, pin, 3);
    }
    for m in [USI14_MUX, USI1_MUX] {
        wr(m, rd(m) & !(1 << 4));
    }
    for _ in 0..1000 {
        unsafe { core::arch::asm!("nop") };
    }
    crate::hsi2c::bring_up(PMIC_BUS.base, PMIC_BUS.usi_mode, FS_DIV, 0xFF_FFFF);
    crate::hsi2c::bring_up(SENSOR_BUS.base, SENSOR_BUS.usi_mode, FS_DIV, 0x2_0000);
    for b in [&PMIC_BUS, &SENSOR_BUS] {
        line(rep, alloc::format!("{}: ready {} (USI mode G#{:X}, USI_CON G#{:X}, CTL G#{:X}, CONF G#{:X}, FS1 G#{:X} FS2 G#{:X} FS3 G#{:X})\n",
            b.name, crate::hsi2c::ready(b.base, b.usi_mode), rd(b.usi_mode), rd(b.base + 0xC4), rd(b.base), rd(b.base + 0x40), rd(b.base + 0x60), rd(b.base + 0x64), rd(b.base + 0x68)));
    }
    line(rep, alloc::format!("gpp16 CON G#{:X} PUD G#{:X} DAT G#{:X}; gpp2 CON G#{:X} PUD G#{:X} DAT G#{:X}; USI muxes 14 G#{:X} 1 G#{:X}\n", rd(gpp16), rd(gpp16 + 8), rd(gpp16 + 4), rd(gpp2), rd(gpp2 + 8), rd(gpp2 + 4), rd(USI14_MUX), rd(USI1_MUX)));
}

/// This board's camera PMIC bus: its controller and its USI mode word (komodo's is hsi2c_4, `KOMODO_PMIC_BUS`; husky's and akita's USI14).
pub fn pmic_bus() -> (usize, usize) {
    if crate::board::komodo() { (KOMODO_PMIC_BUS, KOMODO_PMIC_MODE) } else { (PMIC_BUS.base, PMIC_BUS.usi_mode) }
}

/// Read one camera-PMIC register.
pub fn pmic_read(reg: u16) -> Result<u8, u32> {
    let mut v = [0u8; 1];
    crate::hsi2c::write_read(pmic_bus().0, PMIC_ADDR, &reg.to_be_bytes(), &mut v)?;
    Ok(v[0])
}


/// A CMU gate lets the clock through unless it is under manual control (bit 20) with its value (bit 21) clear; with manual off, hardware gating (bit 28) ungates on access (cal-if ra.c `ra_get_gate`).
pub fn gate_open(v: u32) -> bool {
    !(v & (1 << 20) != 0 && v & (1 << 21) == 0)
}

fn line(rep: &mut Vec<u8>, s: alloc::string::String) {
    rep.extend_from_slice(s.as_bytes());
}


/// Sub-PMIC GPIOx_SET is G#08 + x in its GPIO block (s2mpg15-register.h); bit 6 enables the output, bit 5 is the level (s2mpg1415-gpio.c).
const GPIO_OEN_OUT: u8 = 0x60;
fn sub_gpio_high(n: u32) -> Result<(), u32> {
    acpm::update(acpm::SUB, acpm::T_GPIO, 0x08 + n, GPIO_OEN_OUT, GPIO_OEN_OUT)
}

fn spin_us(us: u64) {
    let t = crate::platform::cntpct() + crate::platform::cntfrq() / 1_000_000 * us;
    while crate::platform::cntpct() < t {}
}

/// komodo's camera PMIC bus: hsi2c_4 (husky's tele sensor's controller), its pins gpp8-0 and gpp8-1 at function 3 with no pull, its USI mode word and clock mux husky's `TELE` bus's (zuma-caimito-camera-pmic.dtsi; komodo's live device tree, `hsi2c4-bus`).
/// husky's and akita's PMIC bus, USI14, is a disabled node on komodo.
pub const KOMODO_PMIC_BUS: usize = 0x108B_0000;
const KOMODO_PMIC_MODE: usize = SYSREG_PERIC0 + 0xC;
const KOMODO_PMIC_MUX: usize = CMU_PERIC0 + 0x680;

/// komodo's camera PMIC bus up from cold: its pins at function 3 with no pull, its USI's clock from the oscillator (the I2C timing `FS_DIV` is counted on it), the controller brought up.
fn komodo_pmic_bus_up() {
    let bank = GPIO_PERIC0 + GPP8;
    for pin in 0..2 {
        pin_field(bank, pin, 3);
        pin_field(bank + 8, pin, 0);
    }
    wr(KOMODO_PMIC_MUX, rd(KOMODO_PMIC_MUX) & !(1 << 4));
    spin_us(100);
    crate::hsi2c::bring_up(KOMODO_PMIC_BUS, KOMODO_PMIC_MODE, FS_DIV, 0xFF_FFFF);
}

/// komodo's buck-boost (the RT6160 at G#77 on the PMIC's bus, the supply of the PMIC's LDO1 to 5 inputs) set as its device tree asks once its enable is high: 3.2 V and forced PWM (zuma-caimito-camera-pmic.dtsi: 3200000 both ends, `regulator-initial-mode` 1).
/// Out of its enable it holds 3.2 V in one select register and 3.45 V in the other (read 2026-12-22: VSELL G#2F, VSELH G#39; 2025 mV + 25 mV a step, rt6160-regulator.c), and which one its select pin picks on this board is not known: both are written to 3.2 V, so the output is the tree's either way.
fn komodo_buck_boost(rep: &mut Vec<u8>) {
    let b = KOMODO_PMIC_BUS;
    let get = |reg: u8| -> Result<u8, u32> {
        let mut v = [0u8; 1];
        crate::hsi2c::write_read(b, 0x77, &[reg], &mut v)?;
        Ok(v[0])
    };
    let r = (|| -> Result<alloc::string::String, u32> {
        let (l0, h0, c0) = (get(4)?, get(5)?, get(1)?);
        // The select fields are bits 0 to 6; bit 7 is kept as read.
        crate::hsi2c::write_bytes(b, 0x77, &[4, l0 & 0x80 | 0x2F])?;
        crate::hsi2c::write_bytes(b, 0x77, &[5, h0 & 0x80 | 0x2F])?;
        crate::hsi2c::write_bytes(b, 0x77, &[1, c0 | 1 << 3])?;
        Ok(alloc::format!("VSELL G#{l0:02X} -> G#{:02X}, VSELH G#{h0:02X} -> G#{:02X}, control G#{c0:02X} -> G#{:02X}, status G#{:02X}", get(4)?, get(5)?, get(1)?, get(2)?))
    })();
    line(rep, alloc::format!("RT6160 buck-boost to 3.2 V, forced PWM: {}\n", r.unwrap_or_else(|e| alloc::format!("FAILED G#{e:X}"))));
}

/// komodo's camera bring-up, step 1 (`diag "cam id"`, development builds): the main module powered by its device-tree sequence (`power_module`: the PMIC's supplies, the rails programmed and verified with all off, each step with its delay), its sensor's identity read at G#0000 (husky's main answers G#08EF there), then everything down again.
/// The companions on its bus are asked for one byte each too (the lens and OIS controller at G#24, the actuator at G#0C), which says who acknowledges and nothing more.
pub fn komodo_main_id(rep: &mut Vec<u8>) {
    if !crate::board::komodo() {
        line(rep, alloc::format!("cam id: komodo's probe, and this board is not komodo\n"));
        return;
    }
    let m = &KOMODO_MAIN;
    // The master clock's words in CMU_TOP as the boot left them (cmucal-sfr.c, zuma's table: CIS_CLK3's mux G#101C, divider G#181C, gate G#2044, and its pad's request word G#3010), read before anything is powered: the sensor answers nothing without its clock.
    let clk = |rep: &mut Vec<u8>, when: &str| line(rep, alloc::format!("CIS_CLK3 {when}: mux G#{:X}, divider G#{:X}, gate G#{:X} ({}), pad request G#{:X}\n", rd(CMU_TOP + 0x101C), rd(CMU_TOP + 0x181C), rd(CMU_TOP + 0x2044), if gate_open(rd(CMU_TOP + 0x2044)) { "open" } else { "shut" }, rd(CMU_TOP + 0x3010)));
    clk(rep, "cold");
    // The device tree names two clocks for this sensor, CIS_CLK3 and GATE_DFTMUX_CMU_CIS_CLK3, and Linux enables both at the sensor's power-up: the second is the pad's request word's enable (bit 0), which the boot leaves clear on komodo (read 2026-12-22: G#2, and with it clear the sensor acknowledged nothing while its actuator did).
    // Set for the probe and cleared at its end.
    const PAD: usize = CMU_TOP + 0x3010;
    wr(PAD, rd(PAD) | 1);
    if !power_module(m, rep) {
        wr(PAD, rd(PAD) & !1);
        return;
    }
    clk(rep, "with the module on");
    // The sensor's bus brought up now its pads are powered (before, its lines read low and its master busy, as husky's).
    module_bus_up(m);
    let bank = GPIO_PERIC0 + m.bus_bank;
    line(rep, alloc::format!("hsi2c_5: ready {} (USI mode G#{:X}, CTL G#{:X}, CONF G#{:X}, TRANS_STATUS G#{:X}); gpp10 CON G#{:X} PUD G#{:X} DAT G#{:X}; gpp9 CON G#{:X} DAT G#{:X}\n", crate::hsi2c::ready(m.bus, m.usi_mode), rd(m.usi_mode), rd(m.bus), rd(m.bus + 0x40), rd(m.bus + 0x50), rd(bank), rd(bank + 8), rd(bank + 4), rd(GPIO_PERIC0 + GPP9), rd(GPIO_PERIC0 + GPP9 + 4)));
    if crate::hsi2c::ready(m.bus, m.usi_mode) {
        let mut id = [0u8; 2];
        match crate::hsi2c::write_read(m.bus, SENSOR_ADDR, &[0, 0], &mut id) {
            Ok(()) => line(rep, alloc::format!("sensor (G#3D) identity at G#0000: G#{:02X}{:02X}\n", id[0], id[1])),
            Err(e) => line(rep, alloc::format!("sensor (G#3D) identity: error G#{e:X} (TRANS_STATUS G#{:X}, INT_STATUS G#{:X})\n", rd(m.bus + 0x50), rd(m.bus + 0x24))),
        }
        for (addr, what) in [(0x24u8, "lens and OIS controller"), (0x0Cu8, "actuator")] {
            crate::hsi2c::bring_up(m.bus, m.usi_mode, FS_DIV, 0x2_0000);
            let mut v = [0u8; 1];
            let r = crate::hsi2c::write_read(m.bus, addr, &[0], &mut v);
            line(rep, alloc::format!("{what} (G#{addr:02X}): {}\n", match r { Ok(()) => alloc::format!("acknowledged, first byte G#{:02X}", v[0]), Err(e) => alloc::format!("no answer (G#{e:X})") }));
        }
    }
    power_down_module(m, rep);
    wr(PAD, rd(PAD) & !1);
}

/// komodo's camera bring-up, step 0 (`diag "cam pmic"`, development builds; owner, 2026-12-22: "start working on camera bringup"): the camera PMIC found on its bus, nothing powered.
/// The chip select raised (sub GPIO0, where Android leaves it; cold it reads low), the bus's pins and clock set, the controller brought up, the buck-boost enable raised for the reads and dropped after, then reads alone: the pattern ID (REVISION_AB is 03 31 B1, what its own Android's log says of it), the enable matrix and every rail's cold voltage code.
/// No rail is enabled and no voltage written: the rail table for komodo is not in this build.
pub fn komodo_pmic_probe(rep: &mut Vec<u8>) {
    if !crate::board::komodo() {
        line(rep, alloc::format!("cam pmic: komodo's probe, and this board is not komodo\n"));
        return;
    }
    let hex = |r: Result<u8, u32>| r.map(|v| alloc::format!("G#{v:02X}")).map_err(|e| alloc::format!("G#{e:X}"));
    let before = acpm::read(acpm::SUB, acpm::T_GPIO, 0x08);
    let set = sub_gpio_high(0);
    line(rep, alloc::format!("sub GPIO0 chip select: was {:?}, set {:?}, reads {:?}\n", hex(before), set.map_err(|e| alloc::format!("G#{e:X}")), hex(acpm::read(acpm::SUB, acpm::T_GPIO, 0x08))));
    spin_us(2000);
    let bank = GPIO_PERIC0 + GPP8;
    for pin in 0..2 {
        pin_field(bank, pin, 3);
        pin_field(bank + 8, pin, 0);
    }
    wr(KOMODO_PMIC_MUX, rd(KOMODO_PMIC_MUX) & !(1 << 4));
    spin_us(100);
    crate::hsi2c::bring_up(KOMODO_PMIC_BUS, KOMODO_PMIC_MODE, FS_DIV, 0xFF_FFFF);
    let b = KOMODO_PMIC_BUS;
    line(rep, alloc::format!("hsi2c_4: ready {} (USI mode G#{:X}, USI_CON G#{:X}, CTL G#{:X}, CONF G#{:X}); gpp8 CON G#{:X} PUD G#{:X} DAT G#{:X}; mux G#{:X}\n", crate::hsi2c::ready(b, KOMODO_PMIC_MODE), rd(KOMODO_PMIC_MODE), rd(b + 0xC4), rd(b), rd(b + 0x40), rd(bank), rd(bank + 8), rd(bank + 4), rd(KOMODO_PMIC_MUX)));
    if !crate::hsi2c::ready(b, KOMODO_PMIC_MODE) {
        return;
    }
    spin_us(5000);
    // With the chip select alone the PMIC did not acknowledge (komodo, 2026-12-22, error G#4 with both bus lines high): husky's and akita's ID reads have the buck-boost enable (sub GPIO1) high before them (`pmic_power_on`), so it is raised here too, for the probe alone, and dropped at its end.
    // The buck-boost is the RT6160 at G#77 on this same bus: its six registers are read with its enable low and again high, which also says whether the bus itself answers. Its output feeds the PMIC's LDO inputs alone, and no LDO is enabled here.
    let bb = |rep: &mut Vec<u8>, when: &str| {
        let mut s = alloc::format!("RT6160 (G#77) {when}:");
        for reg in 0u8..6 {
            let mut v = [0u8; 1];
            match crate::hsi2c::write_read(b, 0x77, &[reg], &mut v) {
                Ok(()) => s.push_str(&alloc::format!(" G#{:02X}", v[0])),
                Err(e) => s.push_str(&alloc::format!(" (G#{e:X})")),
            }
        }
        s.push('\n');
        line(rep, s);
    };
    bb(rep, "with its enable low");
    crate::hsi2c::bring_up(KOMODO_PMIC_BUS, KOMODO_PMIC_MODE, FS_DIV, 0xFF_FFFF);
    let set = sub_gpio_high(1);
    line(rep, alloc::format!("sub GPIO1 buck-boost enable: set {:?}, reads {:?}\n", set.map_err(|e| alloc::format!("G#{e:X}")), hex(acpm::read(acpm::SUB, acpm::T_GPIO, 0x09))));
    spin_us(5000);
    bb(rep, "with its enable high");
    crate::hsi2c::bring_up(KOMODO_PMIC_BUS, KOMODO_PMIC_MODE, FS_DIV, 0xFF_FFFF);
    spin_us(5000);
    let down = |rep: &mut Vec<u8>| {
        let r = acpm::update(acpm::SUB, acpm::T_GPIO, 0x09, 0x40, 0x60);
        line(rep, alloc::format!("sub GPIO1 buck-boost enable low again: {:?}, reads {:?}\n", r.map_err(|e| alloc::format!("G#{e:X}")), hex(acpm::read(acpm::SUB, acpm::T_GPIO, 0x09))));
    };
    let read = |reg: u16| -> Result<u8, u32> {
        let mut v = [0u8; 1];
        crate::hsi2c::write_read(b, PMIC_ADDR, &reg.to_be_bytes(), &mut v)?;
        Ok(v[0])
    };
    let mut s = alloc::string::String::from("SLG51002 pattern ID:");
    for r in 0x1105u16..=0x1107 {
        match read(r) {
            Ok(v) => s.push_str(&alloc::format!(" G#{v:02X}")),
            Err(e) => {
                s.push_str(&alloc::format!(" error G#{e:X}: TRANS_STATUS G#{:X} INT_STATUS G#{:X} FIFO_STATUS G#{:X}\n", rd(b + 0x50), rd(b + 0x24), rd(b + 0x30)));
                line(rep, s);
                down(rep);
                return;
            }
        }
    }
    s.push('\n');
    line(rep, s);
    line(rep, alloc::format!("enable matrix (MATRIX_CONF_A): {:?}\n", hex(read(MATRIX_A))));
    for rail in RAILS.iter() {
        let n = &rail.name[..4];
        line(rep, alloc::format!("  {n} cold: code {:?}, the chip's range {:?} to {:?} (base A#{} mV, step A#{} mV)\n", hex(read(rail.vsel)), hex(read(rail.range)), hex(read(rail.range + 1)), rail.base_mv, rail.step_mv));
    }
    down(rep);
}

/// Power the camera PMIC. Its I2C interface needs chip select (sub GPIO0) high: Android keeps it high whenever the camera is closed and the chip does not acknowledge without it (measured 2026-10-19: debugfs gpio shows cs hi / bb lo / buck lo closed, all hi open; ferros cold had cs low and every address NACKed). Then the driver's `slg51002_power_on`: buck-boost enable (sub GPIO1) high, 2 ms, buck enable (sub GPIO3) high, 2 ms. Then read its pattern ID.
/// akita's device tree names only the chip select (sub GPIO0) and the buck-boost (sub GPIO1, its RT6160 at G#77 on hsi2c_9, 3.2 V under Linux) for its camera PMIC, no buck enable: its sub GPIO3 is nobody's, so it is never driven there.
pub fn pmic_power_on(rep: &mut Vec<u8>) {
    // komodo's device tree, as akita's, names the chip select and the buck-boost enable alone for the PMIC; its sub GPIO2 is the 1.35 V buck's enable, a step of each module's own sequence, and it names no sub GPIO3.
    let supplies: &[(u32, &str)] = if crate::board::akita() || crate::board::komodo() { &[(0, "GPIO0 chip select"), (1, "GPIO1 buck-boost")] } else { &[(0, "GPIO0 chip select"), (1, "GPIO1 buck-boost"), (3, "GPIO3 buck")] };
    let (pmic_base, pmic_mode) = pmic_bus();
    if crate::board::komodo() {
        komodo_pmic_bus_up();
    }
    for &(n, label) in supplies {
        let r = sub_gpio_high(n);
        let v = acpm::read(acpm::SUB, acpm::T_GPIO, 0x08 + n);
        line(rep, alloc::format!("{label}: set {:?}, reads {:?}\n", r.map_err(|e| alloc::format!("G#{e:X}")), v.map(|x| alloc::format!("G#{x:X}")).map_err(|e| alloc::format!("G#{e:X}"))));
        spin_us(2000);
    }
    if !crate::hsi2c::ready(pmic_base, pmic_mode) {
        line(rep, alloc::format!("PMIC bus not up (`buses_up` first)\n"));
        return;
    }
    // A failed attempt on the unpowered chip leaves bytes in the TX FIFO: reset the controller before the first real transfer, and give the chip a few more milliseconds (the first read straight after the driver's 2 ms delays was not acknowledged).
    crate::hsi2c::bring_up(pmic_base, pmic_mode, FS_DIV, 0xFF_FFFF);
    spin_us(5000);
    if crate::board::komodo() {
        komodo_buck_boost(rep);
    }
    let mut s = alloc::string::String::from("SLG51002 pattern ID:");
    for r in 0x1105u16..=0x1107 {
        match pmic_read(r) {
            Ok(v) => s.push_str(&alloc::format!(" G#{v:02X}")),
            Err(e) => {
                let b = pmic_base;
                s.push_str(&alloc::format!(" error G#{e:X}: TRANS_STATUS G#{:X} INT_STATUS G#{:X} FIFO_STATUS G#{:X}", rd(b + 0x50), rd(b + 0x24), rd(b + 0x30)));
                break;
            }
        }
    }
    s.push('\n');
    line(rep, s);
}


/// Camera-PMIC regulator enables: one bit per LDO in SYSCTL_MATRIX_CONF_A (slg51002-regulator.c `enable_mask = BIT(id)`, LDO1 = bit 0 .. LDO8 = bit 7); the GPIO4 load switch is bit 0 of GPIO4_CTRL (= MUXARRAY_INPUT_SEL_19).
const MATRIX_A: u16 = 0x110D;
const GPIO4_CTRL: u16 = 0x1713;

/// One camera-PMIC rail: V = `base_mv` + code × `step_mv` (slg51002-regulator.c: LDO1-5 base 1.2 V step 10 mV, LDO6-8 base 0.4 V step 5 mV).
/// `target_mv` is what the module wants, from the device tree's consumer nodes, and it is the thing an overvoltage is measured against — not the regulator's own range, which is far wider than any rail's consumer can take.
struct Rail {
    name: &'static str,
    vsel: u16,
    code: u8,
    /// The chip's own min/max code for this rail, a register pair.
    range: u16,
    base_mv: u32,
    step_mv: u32,
    target_mv: u32,
}

/// Every rail on the camera PMIC, with the voltage its consumer actually wants.
/// The chip's cold defaults are not the camera's (LDO1 G#A5 = 2.85 V where the module wants 2.25 V, LDO8 G#8C = 1.10 V where it wants 0.97 V): Linux sets these when it registers the regulators at boot, which is why a camera-open capture never shows them, and why writing a wrong code here is an ordinary mistake rather than an exotic one.
/// The targets are the vendor's own, read out of a running Android (2026-10-21): the slg51002 rails are registered with Linux's regulator framework, so every one of them publishes its voltage under /sys/class/regulator, which is a safer source than any capture and settles four rails no capture had ever shown. Register addresses from slg51002.h; LDO1-5 are the 1.2 V/10 mV group and LDO6-8 the 0.4 V/5 mV one.
/// Enable bits are one per LDO in SYSCTL_MATRIX_CONF_A (`enable_mask = BIT(id)`), so LDO1 is bit 0 and LDO8 is bit 7.
const RAILS: [Rail; 8] = [
    Rail { name: "LDO1 2.25 V", vsel: 0x2000, code: 0x69, range: 0x2060, base_mv: 1200, step_mv: 10, target_mv: 2250 },
    Rail { name: "LDO2 2.95 V", vsel: 0x2200, code: 0xAF, range: 0x2260, base_mv: 1200, step_mv: 10, target_mv: 2950 },
    Rail { name: "LDO3 2.25 V", vsel: 0x2300, code: 0x69, range: 0x2360, base_mv: 1200, step_mv: 10, target_mv: 2250 },
    Rail { name: "LDO4 2.95 V", vsel: 0x2500, code: 0xAF, range: 0x2560, base_mv: 1200, step_mv: 10, target_mv: 2950 },
    Rail { name: "LDO5 2.90 V", vsel: 0x2700, code: 0xAA, range: 0x2760, base_mv: 1200, step_mv: 10, target_mv: 2900 },
    Rail { name: "LDO6 1.10 V", vsel: 0x2900, code: 0x8C, range: 0x2960, base_mv: 400, step_mv: 5, target_mv: 1100 },
    Rail { name: "LDO7 1.06 V", vsel: 0x3100, code: 0x84, range: 0x3160, base_mv: 400, step_mv: 5, target_mv: 1060 },
    Rail { name: "LDO8 0.97 V", vsel: 0x3200, code: 0x72, range: 0x3260, base_mv: 400, step_mv: 5, target_mv: 970 },
];

/// akita's rails, from its device tree (the factory MP overlay, dtbo 18, the same as zuma-akita-camera.dtsi): every one with its minimum equal to its maximum, so Linux sets exactly this at boot.
/// Not one is husky's: LDO3 is akita main's 1.8 V I/O where husky's is 2.25 V (25 % over, which the guard against husky's table would not have seen), LDO1 2.9 V, LDO2, 4 and 5 2.8 V, LDO6 and 7 1.2 V, LDO8 1.1 V (its cold code, G#8C).
/// The same chip, so the same registers and steps; whether Android's readout (/sys/class/regulator) agrees is unmeasured.
const RAILS_AKITA: [Rail; 8] = [
    Rail { name: "LDO1 2.90 V", vsel: 0x2000, code: 0xAA, range: 0x2060, base_mv: 1200, step_mv: 10, target_mv: 2900 },
    Rail { name: "LDO2 2.80 V", vsel: 0x2200, code: 0xA0, range: 0x2260, base_mv: 1200, step_mv: 10, target_mv: 2800 },
    Rail { name: "LDO3 1.80 V", vsel: 0x2300, code: 0x3C, range: 0x2360, base_mv: 1200, step_mv: 10, target_mv: 1800 },
    Rail { name: "LDO4 2.80 V", vsel: 0x2500, code: 0xA0, range: 0x2560, base_mv: 1200, step_mv: 10, target_mv: 2800 },
    Rail { name: "LDO5 2.80 V", vsel: 0x2700, code: 0xA0, range: 0x2760, base_mv: 1200, step_mv: 10, target_mv: 2800 },
    Rail { name: "LDO6 1.20 V", vsel: 0x2900, code: 0xA0, range: 0x2960, base_mv: 400, step_mv: 5, target_mv: 1200 },
    Rail { name: "LDO7 1.20 V", vsel: 0x3100, code: 0xA0, range: 0x3160, base_mv: 400, step_mv: 5, target_mv: 1200 },
    Rail { name: "LDO8 1.10 V", vsel: 0x3200, code: 0x8C, range: 0x3260, base_mv: 400, step_mv: 5, target_mv: 1100 },
];

/// komodo's rails, from its device tree (zuma-komodo-camera.dtsi, each with its minimum equal to its maximum; its own live tree reads the same): LDO1 2.25 V (the main's analogue), LDO2 and 3 2.85 V, LDO4 2.95 V, LDO5 2.9 V, LDO6 and 7 1.15 V.
/// Cold the chip holds LDO1 at 2.85 V, LDO3 at 1.8 V, LDO4 at 2.9 V and LDO5 at 2.85 V (read 2026-12-22), so they are programmed before any enable, as husky's.
/// LDO8 has no consumer on komodo and is never enabled: its row is its cold code, so the programming pass writes what is there.
const RAILS_KOMODO: [Rail; 8] = [
    Rail { name: "LDO1 2.25 V", vsel: 0x2000, code: 0x69, range: 0x2060, base_mv: 1200, step_mv: 10, target_mv: 2250 },
    Rail { name: "LDO2 2.85 V", vsel: 0x2200, code: 0xA5, range: 0x2260, base_mv: 1200, step_mv: 10, target_mv: 2850 },
    Rail { name: "LDO3 2.85 V", vsel: 0x2300, code: 0xA5, range: 0x2360, base_mv: 1200, step_mv: 10, target_mv: 2850 },
    Rail { name: "LDO4 2.95 V", vsel: 0x2500, code: 0xAF, range: 0x2560, base_mv: 1200, step_mv: 10, target_mv: 2950 },
    Rail { name: "LDO5 2.90 V", vsel: 0x2700, code: 0xAA, range: 0x2760, base_mv: 1200, step_mv: 10, target_mv: 2900 },
    Rail { name: "LDO6 1.15 V", vsel: 0x2900, code: 0x96, range: 0x2960, base_mv: 400, step_mv: 5, target_mv: 1150 },
    Rail { name: "LDO7 1.15 V", vsel: 0x3100, code: 0x96, range: 0x3160, base_mv: 400, step_mv: 5, target_mv: 1150 },
    Rail { name: "LDO8 1.10 V", vsel: 0x3200, code: 0x8C, range: 0x3260, base_mv: 400, step_mv: 5, target_mv: 1100 },
];

/// This board's rails.
fn rails() -> &'static [Rail; 8] {
    if crate::board::akita() {
        &RAILS_AKITA
    } else if crate::board::komodo() {
        &RAILS_KOMODO
    } else {
        &RAILS
    }
}


/// Refuse a voltage code that would put more than a tenth over target on a rail.
///
/// This is the only irreversible mistake in the camera path. The sensor's digital core runs at 0.97 V and its regulator will happily deliver 1.675 V — inside the chip's declared range, past anything the die survives, and gone for good with no recovery of any kind. The guard is deliberately asymmetric: undervoltage only means the part does not work, so anything at or below target passes, while overvoltage is capped at ten percent to leave room for a deliberate experiment and none for an encoding slip.
/// Returns the code's millivolts, or the reason it was refused.
fn check_rail(r: &Rail, code: u8) -> Result<u32, alloc::string::String> {
    let mv = r.base_mv + code as u32 * r.step_mv;
    let ceiling = r.target_mv + r.target_mv / 10;
    if mv > ceiling {
        return Err(alloc::format!("REFUSED: code G#{code:02X} is A#{mv} mV, over the A#{ceiling} mV ceiling for a A#{} mV rail", r.target_mv));
    }
    Ok(mv)
}


fn pmic_write(reg: u16, val: u8) -> Result<(), u32> {
    let r = reg.to_be_bytes();
    crate::hsi2c::write_bytes(pmic_bus().0, PMIC_ADDR, &[r[0], r[1], val])
}

/// Set one LDO's enable bit and read the matrix back.
fn ldo_on(bit: u32) -> Result<u8, u32> {
    let m = pmic_read(MATRIX_A)?;
    pmic_write(MATRIX_A, m | (1 << bit) as u8)?;
    pmic_read(MATRIX_A)
}

/// Drive a PERIC0 pin as an output at `high`: level first, then direction, so it never glitches the other way.
fn pin_out(bank: usize, pin: u32, high: bool) {
    let a = GPIO_PERIC0 + bank;
    let d = rd(a + 4);
    wr(a + 4, if high { d | (1 << pin) } else { d & !(1 << pin) });
    pin_field(a, pin, 1);
}

/// Every camera-PMIC rail's voltage programmed and read back while every rail is off, each code thru the overvoltage guard and inside the chip's own range before it reaches the chip; refused (false) when any rail is already on or the chip does not answer.
/// The step every module's power-up begins with (the main's `power_up`, the others' `power_module`): no enable bit is set before this has passed.
fn program_rails(rep: &mut Vec<u8>) -> bool {
    let hex = |e: u32| alloc::format!("G#{e:X}");
    match pmic_read(MATRIX_A) {
        Ok(0) => {}
        Ok(m) => {
            line(rep, alloc::format!("refusing: camera-PMIC rails already on (MATRIX_CONF_A G#{m:02X})\n"));
            return false;
        }
        Err(e) => {
            line(rep, alloc::format!("refusing: camera PMIC not answering (G#{e:X})\n"));
            return false;
        }
    }
    for rail in rails().iter() {
        let (name, vsel, code, range) = (rail.name, rail.vsel, rail.code, rail.range);
        let r = (|| -> Result<alloc::string::String, alloc::string::String> {
            // The overvoltage guard before anything else, so a bad code never reaches the chip.
            let mv = check_rail(rail, code)?;
            let lo = pmic_read(range).map_err(hex)?;
            let hi = pmic_read(range + 1).map_err(hex)?;
            if code < lo || code > hi {
                return Err(alloc::format!("code G#{code:02X} outside the chip's range G#{lo:02X}..G#{hi:02X}"));
            }
            let before = pmic_read(vsel).map_err(hex)?;
            pmic_write(vsel, code).map_err(hex)?;
            let after = pmic_read(vsel).map_err(hex)?;
            if after != code {
                return Err(alloc::format!("wrote G#{code:02X}, reads G#{after:02X}"));
            }
            Ok(alloc::format!("G#{before:02X} -> G#{after:02X}, A#{mv} mV"))
        })();
        match r {
            Ok(s) => line(rep, alloc::format!("  {name}: {s}\n")),
            Err(s) => {
                line(rep, alloc::format!("  {name}: FAILED {s}\n"));
                return false;
            }
        }
    }
    true
}

/// Power the main camera module in `module_power_seq@0` order with its delays, after programming and verifying the rail voltages. Refuses if any camera-PMIC rail is already on. On any failure it powers back down.
pub fn power_up(rep: &mut Vec<u8>) -> bool {
    pmic_power_on(rep);
    let step = |rep: &mut Vec<u8>, label: &str, r: Result<alloc::string::String, alloc::string::String>| -> bool {
        match r {
            Ok(s) => {
                line(rep, alloc::format!("  {label}: {s}\n"));
                true
            }
            Err(s) => {
                line(rep, alloc::format!("  {label}: FAILED {s}\n"));
                false
            }
        }
    };
    let hex = |e: u32| alloc::format!("G#{e:X}");
    if !program_rails(rep) {
        power_down(rep);
        return false;
    }
    let ldo = |bit: u32| ldo_on(bit).map(|m| alloc::format!("matrix G#{m:02X}")).map_err(hex);
    let sub = |n: u32| sub_gpio_high(n).map(|_| alloc::string::String::from("high")).map_err(hex);
    let sub_ldo = |reg: u32| acpm::update(acpm::SUB, acpm::T_PMIC, reg, 0x80, 0x80).and_then(|_| acpm::read(acpm::SUB, acpm::T_PMIC, reg)).map(|v| alloc::format!("ctrl G#{v:02X}")).map_err(hex);
    let seq: [(&str, u64); 6] = [("LDO1 on", 500), ("sensor enable (sub GPIO2)", 10), ("LDO8 on", 750), ("sub LDO26 on", 0), ("sub LDO12 on", 0), ("LDO4 on", 1000)];
    for (i, (label, us)) in seq.iter().enumerate() {
        let r = match i {
            0 => ldo(0),
            1 => sub(2),
            2 => ldo(7),
            3 => sub_ldo(0x48),
            4 => sub_ldo(0x3A),
            _ => ldo(3),
        };
        if !step(rep, label, r) {
            power_down(rep);
            return false;
        }
        spin_us(*us);
    }
    // Master clock out on gpp9-0 (function 2, drive 2; CIS_CLK3 itself already runs cold), ToF reset high.
    let g9 = GPIO_PERIC0 + 0x120;
    pin_field(g9 + 0xC, 0, 2);
    pin_field(g9 + 0x8, 0, 0); // no pull, as Linux runs it (pinconf-pins: PUD 0, DRV 2); cold boot leaves a pull-down
    pin_field(g9, 0, 2);
    line(rep, alloc::format!("  master clock pin: gpp9 CON G#{:X}\n", rd(g9)));
    pin_out(0x1E0, 0, true);
    line(rep, alloc::format!("  ToF reset high: gpp15 DAT G#{:X}\n", rd(GPIO_PERIC0 + 0x1E4)));
    if !step(rep, "LDO5 on", ldo(4)) {
        power_down(rep);
        return false;
    }
    spin_us(1000);
    let g4 = (|| -> Result<alloc::string::String, alloc::string::String> {
        let v = pmic_read(GPIO4_CTRL).map_err(hex)?;
        pmic_write(GPIO4_CTRL, v | 1).map_err(hex)?;
        Ok(alloc::format!("GPIO4_CTRL G#{:02X}", pmic_read(GPIO4_CTRL).map_err(hex)?))
    })();
    if !step(rep, "GPIO4 switch on", g4) {
        power_down(rep);
        return false;
    }
    spin_us(1000);
    // The sensor's reset released (its resume sequence), then 9 ms before the first I2C.
    pin_out(0x40, 2, true);
    spin_us(9000);
    line(rep, alloc::format!("  sensor reset released: gpp2 DAT G#{:X}\n", rd(GPIO_PERIC0 + 0x44)));
    true
}


/// Power the module down in the reverse of `module_power_seq@0`, then the camera PMIC's supplies (chip select stays high, as Android leaves it). Best effort: every step runs even if one fails.
pub fn power_down(rep: &mut Vec<u8>) {
    pin_out(0x40, 2, false);
    if let Ok(v) = pmic_read(GPIO4_CTRL) {
        let _ = pmic_write(GPIO4_CTRL, v & !1);
    }
    for bit in [4u32] {
        if let Ok(m) = pmic_read(MATRIX_A) {
            let _ = pmic_write(MATRIX_A, m & !(1 << bit) as u8);
        }
    }
    pin_out(0x1E0, 0, false);
    pin_out(0x120, 0, false);
    for bit in [3u32] {
        if let Ok(m) = pmic_read(MATRIX_A) {
            let _ = pmic_write(MATRIX_A, m & !(1 << bit) as u8);
        }
    }
    let _ = acpm::update(acpm::SUB, acpm::T_PMIC, 0x3A, 0, 0x80);
    let _ = acpm::update(acpm::SUB, acpm::T_PMIC, 0x48, 0, 0x80);
    for bit in [7u32, 0] {
        if let Ok(m) = pmic_read(MATRIX_A) {
            let _ = pmic_write(MATRIX_A, m & !(1 << bit) as u8);
        }
    }
    let _ = acpm::update(acpm::SUB, acpm::T_GPIO, 0x0A, 0x40, 0x60);
    let m = pmic_read(MATRIX_A);
    let _ = acpm::update(acpm::SUB, acpm::T_GPIO, 0x0B, 0x40, 0x60);
    let _ = acpm::update(acpm::SUB, acpm::T_GPIO, 0x09, 0x40, 0x60);
    line(rep, alloc::format!("powered down: MATRIX_CONF_A before supplies off {:?}; sub GPIO1/2/3 {:?} {:?} {:?}\n",
        m.map(|v| alloc::format!("G#{v:02X}")).map_err(|e| alloc::format!("G#{e:X}")),
        acpm::read(acpm::SUB, acpm::T_GPIO, 0x09).map(|v| alloc::format!("G#{v:02X}")).ok(),
        acpm::read(acpm::SUB, acpm::T_GPIO, 0x0A).map(|v| alloc::format!("G#{v:02X}")).ok(),
        acpm::read(acpm::SUB, acpm::T_GPIO, 0x0B).map(|v| alloc::format!("G#{v:02X}")).ok()));
}

// ---------------------------------------------------------------- the other three modules

/// One step of a module's power sequence (zuma-husky-camera.dtsi `power-up-seqs`), and its delay after, in µs.
#[derive(Clone, Copy)]
pub enum Step {
    /// A camera-PMIC LDO, by its enable bit in MATRIX_CONF_A (LDO1 bit 0 .. LDO8 bit 7).
    Ldo(u32),
    /// A sub-PMIC LDO, by its control register (enable bit 7; its voltage is the boot's): LDO12 G#3A (1.85 V), LDO26 G#48 (3.3 V).
    SubLdo(u32),
    /// A sub-PMIC GPIO driven high (over ACPM).
    SubGpio(u32),
    /// A main-PMIC GPIO driven high (over ACPM; the S2MPG14's GPIO block is laid out as the sub's): komodo's main sensor's digital buck enable (GPIO0) and its OIS motor supply's (GPIO1).
    MainGpio(u32),
    /// A camera-PMIC load switch (`slg51002_gpioN`), by its control register: gpio1 G#1710 .. gpio4 G#1713, bit 0.
    Switch(u16),
    /// The module's master clock out on its pin (`mclk_on`: function 2, no pull, the drive the board's device tree gives it).
    Mclk,
    /// The sensor's reset released.
    Reset,
}

/// A camera module other than the main (whose sequence is `power_up`, measured since 2026-10-19 and left as it runs), from the device tree: its sensor's bus, its pins and its power sequences.
/// The three share the camera PMIC's rails with the main, so one module is powered at a time (the `camera` switch holds one).
pub struct Module {
    pub name: &'static str,
    /// Its sensor's HS-I2C controller, the GPIO bank of its bus's pins (0 and 1, `hsi2cN_bus`: function 3, pull-up), its USI mode word (SYSREG_PERIC0 + `samsung,usi-offset`) and its USI's clock-source mux (cmucal-sfr.c PLL_CON0_MUX_CLKCMU_PERIC0_USIn_USI_USER).
    pub bus: usize,
    pub bus_bank: usize,
    pub usi_mode: usize,
    pub usi_mux: usize,
    /// Its reset pin (bank, pin), and its master clock's pin 0 as (bank, drive), the drive the husky device tree gives it (`sensor_mclkN_fn`: ZUMA_PIN_DRV_X3 is 2, X4 is 3).
    pub reset: (usize, u32),
    pub mclk: (usize, u32),
    /// The power-up sequence and the power-down sequence, each step with its delay after.
    pub up: &'static [(Step, u64)],
    pub down: &'static [(Step, u64)],
}

/// GPP bank offsets inside GPIO_PERIC0 (zuma-pinctrl.dtsi order: G#20 a bank).
const GPP3: usize = 0x60;
const GPP4: usize = 0x80;
const GPP5: usize = 0xA0;
const GPP6: usize = 0xC0;
const GPP7: usize = 0xE0;
const GPP8: usize = 0x100;

/// The sub-PMIC's GPIO2: the main's `enable-gpios`, CAMS_LVBUCK_EN ("for ldo8", the device tree's own comment: the low-voltage buck that feeds the camera PMIC's LDO8).
/// The front camera and the tele list LDO8 as a supply and no enable of their own; under Android the main is powered at boot (`lwis,power-up-to-suspend`) and this line stays high, so it is high whenever they run there.
/// Every ferros reading of it from a cold boot was G#40 (output, low), and nothing in the front camera's or the tele's power-up ever raised it: the one supply of theirs no register comparison could have covered, since their power-up never touches it (docs/CAMERA.md "The other cameras").
/// So their sequences raise it where the main's does (after LDO1, 10 µs before LDO8): a guess from the device tree, to be measured.
/// The ultrawide's sensor streamed with the line low (2026-10-22: its LDO8 is not its sensor's core, LDO6 is), but its lens actuator (G#0F) and EEPROM (G#50) never answered ferros until it was raised (the Pro, 2026-11-21: PROBE found both, and a focus sweep moved its lens): its sequence raises it as the front's and the tele's do.
pub const LV_BUCK_EN: u32 = 2;

/// The ultrawide (oksoko, Sony IMX787): hsi2c_3 (G#108A_0000, gpp6-0/1, USI offset 8), reset gpp6-3, master clock gpp3-0 (CIS_CLK0, `sensor_mclk1`, drive X4).
/// The sequence is the device tree's (`sensor@2` power-up-seqs and delays); the harness's own order (October, the same rails and switch, LDO2/4/6 in table order, the switch before the clock, 9 ms after the reset) also answered and streamed.
pub const ULTRAWIDE: Module = Module {
    name: "ultrawide",
    bus: 0x108A_0000,
    bus_bank: GPP6,
    usi_mode: SYSREG_PERIC0 + 0x8,
    usi_mux: CMU_PERIC0 + 0x670,
    reset: (GPP6, 3),
    mclk: (GPP3, 3),
    up: &[(Step::Ldo(0), 500), (Step::SubGpio(LV_BUCK_EN), 10), (Step::Ldo(7), 750), (Step::SubLdo(0x3A), 0), (Step::Ldo(5), 0), (Step::Ldo(1), 0), (Step::Ldo(3), 1000), (Step::Switch(0x1711), 1000), (Step::Mclk, 1000), (Step::Reset, 10_000)],
    down: &[(Step::Reset, 1000), (Step::Mclk, 1000), (Step::Switch(0x1711), 0), (Step::Ldo(3), 0), (Step::Ldo(1), 0), (Step::Ldo(5), 0), (Step::SubLdo(0x3A), 500), (Step::Ldo(7), 500), (Step::Ldo(0), 0), (Step::SubGpio(LV_BUCK_EN), 0)],
};

/// The front camera (dokkaebi): hsi2c_2 (G#1089_0000, gpp4-0/1, USI offset 4), reset gpp4-2, master clock gpp5-0 (CIS_CLK1, `sensor_mclk2`, drive X3), its lens actuator powered by the shared enable (sub GPIO4).
/// The device tree's sequence (`sensor@1`), with the low-voltage buck's enable (`LV_BUCK_EN`) added where the main raises it.
pub const FRONT: Module = Module {
    name: "front",
    bus: 0x1089_0000,
    bus_bank: GPP4,
    usi_mode: SYSREG_PERIC0 + 0x4,
    usi_mux: CMU_PERIC0 + 0x660,
    reset: (GPP4, 2),
    mclk: (GPP5, 2),
    up: &[(Step::Ldo(0), 500), (Step::SubGpio(LV_BUCK_EN), 10), (Step::Ldo(7), 750), (Step::SubLdo(0x48), 0), (Step::SubLdo(0x3A), 0), (Step::Switch(0x1712), 500), (Step::SubGpio(4), 500), (Step::Mclk, 1000), (Step::Reset, 8000)],
    down: &[(Step::Reset, 0), (Step::SubGpio(4), 0), (Step::Mclk, 1000), (Step::Switch(0x1712), 0), (Step::SubLdo(0x3A), 0), (Step::SubLdo(0x48), 500), (Step::Ldo(7), 500), (Step::Ldo(0), 0), (Step::SubGpio(LV_BUCK_EN), 0)],
};

/// The folded tele (kraken): hsi2c_4 (G#108B_0000, gpp8-0/1, USI offset G#C), reset gpp6-2 (RTCAM_RST_L), master clock gpp7-0 (CIS_CLK2, `sensor_mclk3`, drive X3).
/// The device tree's sequence (`sensor@3`), with the low-voltage buck's enable added as the front's.
/// Its bus's pin bank gpp8 also carries the torch's enable (gpp8-2, torch.rs), which this never touches: the pins are set one field at a time.
pub const TELE: Module = Module {
    name: "tele",
    bus: 0x108B_0000,
    bus_bank: GPP8,
    usi_mode: SYSREG_PERIC0 + 0xC,
    usi_mux: CMU_PERIC0 + 0x680,
    reset: (GPP6, 2),
    mclk: (GPP7, 2),
    up: &[(Step::Ldo(0), 500), (Step::SubGpio(LV_BUCK_EN), 10), (Step::Ldo(7), 750), (Step::SubLdo(0x3A), 300), (Step::Ldo(6), 0), (Step::Ldo(2), 0), (Step::Ldo(4), 500), (Step::Switch(0x1710), 500), (Step::Mclk, 1000), (Step::Reset, 10_000)],
    down: &[(Step::Reset, 0), (Step::Mclk, 0), (Step::Switch(0x1710), 1000), (Step::Ldo(4), 0), (Step::Ldo(6), 0), (Step::SubLdo(0x3A), 500), (Step::Ldo(7), 500), (Step::Ldo(0), 0), (Step::Ldo(2), 0), (Step::SubGpio(LV_BUCK_EN), 0)],
};

// akita (Pixel 8a), from its device tree (the factory MP overlay, dtbo 18, as zuma-akita-camera.dtsi): every module's sequence as written there, every sensor at G#1A, every master clock pin at drive X2 (1), the clocks' own rates left as the cold boot runs them (the 24.576 MHz oscillator: CMU_TOP's CIS_CLK muxes and dividers read 0, 2026-11-15; the main's device tree asks 26 MHz, which only an open's init needs).
// akita's camera PMIC has no load switches in use and no buck enable (`pmic_power_on`), and its sub LDO12 (L12S_CAMIO, the modules' 1.8 V I/O and nothing else on the board) is checked against its 1.8 V before it is enabled (`SubLdo`).

/// GPP2 inside GPIO_PERIC0 (akita's main sensor's bus and reset) and GPP9 (its master clock, CIS_CLK3's pin, as husky's main).
const GPP2: usize = 0x40;
const GPP9: usize = 0x120;

/// akita's main camera (oksoko, Sony IMX787): hsi2c_1 (G#1088_0000, gpp2-0/1, USI offset 0), reset gpp2-2 (RCAM_RST_L), master clock gpp9-0 (CIS_CLK3, `sensor_mclk4`), the sensor enable the sub-PMIC's GPIO2 (its device tree's `enable-gpios`, "CAMS_LVBUCK_EN for ldo8" as husky's comment reads, though no akita module lists LDO8).
/// `sensor@0`: sub LDO12, LDO5, LDO4, LDO1, LDO3, then the enable and 1 ms, the reset released, the clock and 2 ms.
pub const AKITA_MAIN: Module = Module {
    name: "main",
    bus: 0x1088_0000,
    bus_bank: GPP2,
    usi_mode: SYSREG_PERIC0,
    usi_mux: CMU_PERIC0 + 0x650,
    reset: (GPP2, 2),
    mclk: (GPP9, 1),
    up: &[(Step::SubLdo(0x3A), 0), (Step::Ldo(4), 0), (Step::Ldo(3), 0), (Step::Ldo(0), 0), (Step::Ldo(2), 0), (Step::SubGpio(2), 1000), (Step::Reset, 0), (Step::Mclk, 2000)],
    down: &[(Step::Mclk, 0), (Step::Reset, 0), (Step::SubGpio(2), 0), (Step::Ldo(2), 0), (Step::Ldo(0), 0), (Step::Ldo(3), 0), (Step::Ldo(4), 0), (Step::SubLdo(0x3A), 0)],
};

/// akita's ultrawide (leshen-uw): hsi2c_3 (G#108A_0000, gpp6-0/1, USI offset 8), reset gpp6-3, master clock gpp3-0 (CIS_CLK0, `sensor_mclk1`).
/// `sensor@2`: sub LDO12, LDO2, LDO6 and 1 ms, the reset released, the clock and 1 ms.
pub const AKITA_ULTRAWIDE: Module = Module {
    name: "ultrawide",
    bus: 0x108A_0000,
    bus_bank: GPP6,
    usi_mode: SYSREG_PERIC0 + 0x8,
    usi_mux: CMU_PERIC0 + 0x670,
    reset: (GPP6, 3),
    mclk: (GPP3, 1),
    up: &[(Step::SubLdo(0x3A), 0), (Step::Ldo(1), 0), (Step::Ldo(5), 1000), (Step::Reset, 0), (Step::Mclk, 1000)],
    down: &[(Step::Mclk, 0), (Step::Reset, 0), (Step::Ldo(5), 0), (Step::Ldo(1), 0), (Step::SubLdo(0x3A), 1000)],
};

/// akita's front camera (leshen): hsi2c_2 (G#1089_0000, gpp4-0/1, USI offset 4), reset gpp4-2, master clock gpp5-0 (CIS_CLK1, `sensor_mclk2`).
/// `sensor@1`: sub LDO12, LDO2, LDO7 and 1 ms, the reset released, the clock; its device tree gives no time after the clock, and 1 ms is added before the first I2C (Linux's first transfer comes later still, from the HAL).
pub const AKITA_FRONT: Module = Module {
    name: "front",
    bus: 0x1089_0000,
    bus_bank: GPP4,
    usi_mode: SYSREG_PERIC0 + 0x4,
    usi_mux: CMU_PERIC0 + 0x660,
    reset: (GPP4, 2),
    mclk: (GPP5, 1),
    up: &[(Step::SubLdo(0x3A), 0), (Step::Ldo(1), 0), (Step::Ldo(6), 1000), (Step::Reset, 0), (Step::Mclk, 1000)],
    down: &[(Step::Mclk, 0), (Step::Reset, 0), (Step::Ldo(6), 0), (Step::Ldo(1), 0), (Step::SubLdo(0x3A), 0)],
};

/// akita's sub LDO12 (L12S_CAMIO): 1.8 V in its device tree; LDO12S's code is bits 0-5 of its control register, 0.7 V + 25 mV a step (s2mpg15-regulator.c group 6).
const AKITA_LDO12_MV: u32 = 1800;

// komodo (Pixel 9 Pro XL), from its device tree (zuma-komodo-camera.dtsi, `rear_main_camera_power_seq`): the main's sequence as written there, with its delays. The buck-boost (pp3200_bb) is the PMIC's own supply step (`pmic_power_on`).
// Its sensor is at husky's main's address with husky's module name (boitata); its bus is hsi2c_5, which no other board uses, its reset gpp10-2, its master clock husky's pin (gpp9-0, CIS_CLK3) at drive X3. Its digital supply is a buck enabled by a main-PMIC GPIO, where husky's is a camera-PMIC LDO.
// The other three (front, ultrawide, tele: "taotie" sensors ferros has never driven) are not here yet.

/// komodo's sub LDO12 (the modules' I/O), by its device tree.
const KOMODO_LDO12_MV: u32 = 1850;
/// GPP10 inside GPIO_PERIC0 (komodo's main sensor's bus pins 0 and 1 and its reset, pin 2).
const GPP10: usize = 0x140;

pub const KOMODO_MAIN: Module = Module {
    name: "main",
    bus: 0x108C_0000,
    bus_bank: GPP10,
    usi_mode: SYSREG_PERIC0 + 0x10,
    usi_mux: CMU_PERIC0 + 0x690,
    reset: (GPP10, 2),
    mclk: (GPP9, 2),
    // pp1350's 2 ms is its regulator's own ramp (zuma-caimito-camera-pmic.dtsi), which Linux waits before the next step.
    up: &[(Step::SubGpio(2), 2000), (Step::Ldo(0), 1000), (Step::MainGpio(0), 1000), (Step::SubLdo(0x3A), 1000), (Step::Ldo(4), 0), (Step::Ldo(3), 0), (Step::Reset, 1000), (Step::MainGpio(1), 0), (Step::Mclk, 9000)],
    down: &[(Step::Mclk, 0), (Step::MainGpio(1), 0), (Step::Reset, 0), (Step::Ldo(3), 0), (Step::Ldo(4), 0), (Step::SubLdo(0x3A), 0), (Step::MainGpio(0), 0), (Step::Ldo(0), 0), (Step::SubGpio(2), 0)],
};

/// The module the `camera` switch powers for camera `id` (ferros_cam cams). husky: 0 the main, whose own `power_up` runs (none here); 1 the ultrawide, 2 the front, 3 the tele. akita: 0 the main, 1 the ultrawide, 2 the front, every one a `Module`.
pub fn module(id: u8) -> Option<&'static Module> {
    if crate::board::komodo() {
        return match id {
            0 => Some(&KOMODO_MAIN),
            _ => None,
        };
    }
    if crate::board::akita() {
        return match id {
            0 => Some(&AKITA_MAIN),
            1 => Some(&AKITA_ULTRAWIDE),
            2 => Some(&AKITA_FRONT),
            _ => None,
        };
    }
    match id {
        1 => Some(&ULTRAWIDE),
        2 => Some(&FRONT),
        3 => Some(&TELE),
        _ => None,
    }
}

/// A module's sensor bus: its pins muxed (function 3, pull-up), its USI's clock taken from the oscillator (as the main's: the I2C timing `FS_DIV` is counted on it), the controller brought up. Before the module's power its lines read held low (the main's did, 2026-11-14), so the switch brings it up again after.
pub fn module_bus_up(m: &Module) {
    let bank = GPIO_PERIC0 + m.bus_bank;
    for pin in 0..2 {
        pin_field(bank, pin, 3);
        pin_field(bank + 8, pin, 3);
    }
    wr(m.usi_mux, rd(m.usi_mux) & !(1 << 4));
    crate::hsi2c::bring_up(m.bus, m.usi_mode, FS_DIV, 0x2_0000);
}

/// One step on (`on`) or off, its outcome for the report.
fn module_step(m: &Module, s: Step, on: bool) -> Result<alloc::string::String, alloc::string::String> {
    let hex = |e: u32| alloc::format!("G#{e:X}");
    match s {
        Step::Ldo(bit) => {
            let v = pmic_read(MATRIX_A).map_err(hex)?;
            let n = if on { v | (1 << bit) as u8 } else { v & !((1 << bit) as u8) };
            pmic_write(MATRIX_A, n).map_err(hex)?;
            Ok(alloc::format!("LDO{} {}: matrix G#{:02X}", bit + 1, if on { "on" } else { "off" }, pmic_read(MATRIX_A).map_err(hex)?))
        }
        Step::SubLdo(reg) => {
            // akita: the rail's own voltage read and held to the guard's tenth over its device tree's 1.8 V before its enable (the code is the boot's, never written here: nothing on ferros has set it, and it is the modules' I/O alone).
            // komodo the same against its tree's 1.85 V (cold it reads G#2E, 1.85 V, 2026-12-22).
            if on && reg == 0x3A && (crate::board::akita() || crate::board::komodo()) {
                let want = if crate::board::akita() { AKITA_LDO12_MV } else { KOMODO_LDO12_MV };
                let c = acpm::read(acpm::SUB, acpm::T_PMIC, reg).map_err(hex)?;
                let mv = 700 + (c & 0x3F) as u32 * 25;
                let ceiling = want + want / 10;
                if mv > ceiling {
                    return Err(alloc::format!("REFUSED: sub LDO12 reads G#{c:02X}, A#{mv} mV, over the A#{ceiling} mV ceiling for its A#{want} mV"));
                }
            }
            acpm::update(acpm::SUB, acpm::T_PMIC, reg, if on { 0x80 } else { 0 }, 0x80).map_err(hex)?;
            Ok(alloc::format!("sub LDO G#{reg:X} {}: ctrl G#{:02X}", if on { "on" } else { "off" }, acpm::read(acpm::SUB, acpm::T_PMIC, reg).map_err(hex)?))
        }
        Step::SubGpio(n) => {
            let before = acpm::read(acpm::SUB, acpm::T_GPIO, 0x08 + n).map_err(hex)?;
            if on {
                sub_gpio_high(n).map_err(hex)?;
            } else {
                acpm::update(acpm::SUB, acpm::T_GPIO, 0x08 + n, 0x40, 0x60).map_err(hex)?;
            }
            Ok(alloc::format!("sub GPIO{n} {}: G#{before:02X} -> G#{:02X}", if on { "high" } else { "low" }, acpm::read(acpm::SUB, acpm::T_GPIO, 0x08 + n).map_err(hex)?))
        }
        Step::MainGpio(n) => {
            // The main PMIC's pin words start at G#05 (S2MPG14_GPIO0_SET), the sub PMIC's at G#08.
            // Measured on komodo: with G#08 here the main sensor's digital buck stayed off and the sensor never acknowledged.
            let before = acpm::read(acpm::MAIN, acpm::T_GPIO, 0x05 + n).map_err(hex)?;
            acpm::update(acpm::MAIN, acpm::T_GPIO, 0x05 + n, if on { GPIO_OEN_OUT } else { 0x40 }, 0x60).map_err(hex)?;
            Ok(alloc::format!("main GPIO{n} {}: G#{before:02X} -> G#{:02X}", if on { "high" } else { "low" }, acpm::read(acpm::MAIN, acpm::T_GPIO, 0x05 + n).map_err(hex)?))
        }
        Step::Switch(reg) => {
            let v = pmic_read(reg).map_err(hex)?;
            pmic_write(reg, if on { v | 1 } else { v & !1 }).map_err(hex)?;
            Ok(alloc::format!("switch G#{reg:X} {}: G#{:02X}", if on { "on" } else { "off" }, pmic_read(reg).map_err(hex)?))
        }
        Step::Mclk => {
            let (bank, drv) = m.mclk;
            let a = GPIO_PERIC0 + bank;
            if on {
                pin_field(a + 0xC, 0, drv);
                pin_field(a + 0x8, 0, 0);
                pin_field(a, 0, 2);
            } else {
                pin_out(bank, 0, false);
            }
            Ok(alloc::format!("master clock pin {}: CON G#{:X} DRV G#{:X}", if on { "on" } else { "off" }, rd(a), rd(a + 0xC)))
        }
        Step::Reset => {
            let (bank, pin) = m.reset;
            pin_out(bank, pin, on);
            Ok(alloc::format!("reset {}: DAT G#{:X}", if on { "released" } else { "held" }, rd(GPIO_PERIC0 + bank + 4)))
        }
    }
}

/// Power a module other than the main: the camera PMIC's supplies (`pmic_power_on`), every rail's voltage programmed and verified while all are off (`program_rails`: refused if any rail is on), then its device-tree sequence with its delays. On any failure it powers back down.
pub fn power_module(m: &Module, rep: &mut Vec<u8>) -> bool {
    pmic_power_on(rep);
    // akita's camera PMIC has never been driven from ferros: only the revision husky's is (REVISION_AB, pattern ID 03 31 B1) goes on. REVISION_AA wants Linux's startup and current-limit writes in the chip's test mode first (slg51002-core.c `slg51002_set_revision_specific_regs`), which ferros does not make.
    if crate::board::akita() || crate::board::komodo() {
        let id: Result<alloc::vec::Vec<u8>, u32> = (0x1105u16..=0x1107).map(pmic_read).collect();
        if id.as_deref() != Ok(&[0x03, 0x31, 0xB1][..]) {
            line(rep, alloc::format!("  {}: FAILED the camera PMIC's pattern ID {:?} is not REVISION_AB (03 31 B1); nothing enabled\n", m.name, id.map_err(|e| alloc::format!("G#{e:X}"))));
            power_down_module(m, rep);
            return false;
        }
    }
    if !program_rails(rep) {
        power_down_module(m, rep);
        return false;
    }
    for &(s, us) in m.up {
        match module_step(m, s, true) {
            Ok(t) => line(rep, alloc::format!("  {}: {t}\n", m.name)),
            Err(t) => {
                line(rep, alloc::format!("  {}: FAILED {t}\n", m.name));
                power_down_module(m, rep);
                return false;
            }
        }
        spin_us(us);
    }
    true
}

/// A module down in its device-tree power-down order with its delays, then the camera PMIC's supplies as the main's `power_down` drops them (chip select stays high, as Android leaves it). Best effort: every step runs even if one fails.
pub fn power_down_module(m: &Module, rep: &mut Vec<u8>) {
    for &(s, us) in m.down {
        if let Err(t) = module_step(m, s, false) {
            line(rep, alloc::format!("  {}: off FAILED {t}\n", m.name));
        }
        spin_us(us);
    }
    let left = pmic_read(MATRIX_A);
    // akita's sub GPIO3 is nobody's (`pmic_power_on`), and komodo's tree names none: left as the boot has it.
    if !crate::board::akita() && !crate::board::komodo() {
        let _ = acpm::update(acpm::SUB, acpm::T_GPIO, 0x0B, 0x40, 0x60);
    }
    let _ = acpm::update(acpm::SUB, acpm::T_GPIO, 0x09, 0x40, 0x60);
    line(rep, alloc::format!("{} powered down: MATRIX_CONF_A before supplies off {:?}\n", m.name, left.map(|v| alloc::format!("G#{v:02X}")).map_err(|e| alloc::format!("G#{e:X}"))));
}

/// The ISP front end's power domain (zuma-pm-domains.dtsi pd_ispfe; flexpmu_cal_local_zuma.h ispfe_on): CONFIGURATION bit 0 on, wait for STATUS bit 0. As in Linux's CAL engine (pmucal_rae.c `pmucal_write_reg`), PMU writes go through EL3 (SMC G#82000504, option 1) and PMU reads are plain reads; EL3 refuses a read request for these registers (returned -22, measured 2026-10-19). Then the domain's prepare call exactly as Linux's exynos-pd makes it (exynos-pd_el3.c `exynos_pd_tz_restore`: SMC G#82000410, wake-up = 1, the domain's `need_smc` address, group 2).
const PD_ISPFE_STATUS: u64 = 0x1546_2484;
const PD_ISPFE_NEED_SMC: u64 = 0x1C01_0204;
const CMU_ISPFE: usize = 0x1C00_0000;
const SYSREG_ISPFE: usize = 0x1C02_0000;
/// CSI link 1 (the main camera's; G#1C05_0000 in the `csis-link-phy` space): its version register reads G#5000.
pub const CSIS_LINK1: usize = 0x1C05_0000;

fn pd_prepare(addr: u64) -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!("smc #0",
            inout("x0") 0x8200_0410u64 => ret, inout("x1") 1u64 => _, inout("x2") addr => _, inout("x3") 2u64 => _,
            out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _,
            out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
    }
    ret
}

/// Whether the ISP front end's power domain reports on.
pub fn fe_powered() -> bool {
    rd(PD_ISPFE_STATUS as usize) & 1 == 1
}

/// S1S_VDD_CAM (sub PMIC BUCK1S, output G#0F, 200 mV + 6.25 mV a step) to 600 mV, where the camera's DVFS puts it while Linux streams (measured 2026-10-21: 537.5 mV idle, 600 mV streaming; INT stays at 568.75 mV either way). A cold boot leaves it at 575 mV. Only ever raised, never lowered.
fn cam_rail(rep: &mut Vec<u8>) {
    let (sub, t) = (crate::acpm::SUB, crate::acpm::T_PMIC);
    let before = crate::acpm::read(sub, t, 0x0F);
    let mut wrote = None;
    if let Ok(c) = before {
        if c < 0x40 {
            wrote = Some(crate::acpm::write(sub, t, 0x0F, 0x40));
            spin_us(1000);
        }
    }
    let after = crate::acpm::read(sub, t, 0x0F);
    let h = |r: Result<u8, u32>| match r { Ok(c) => alloc::format!("G#{c:02X}"), Err(e) => alloc::format!("error G#{e:X}") };
    line(rep, alloc::format!("VDD_CAM: {} -> {} (G#40 = 600 mV, Linux streaming); write {:?}\n", h(before), h(after), wrote));
}

/// CMU_TOP's ISPFE_NOC clock, the source of the front end's bus, the CSI links' ACLK and the D-PHY clock (cmucal-node.c), set as Linux streams it: PLL_SHARED1_D4 undivided, 465 MHz.
/// Cold boot leaves it at PLL_SHARED3_D1 divided by six, 111 MHz. Linux's camera open never writes these registers from the CPU — its DVFS asks the ACPM firmware, which does — so no register capture could show it; the hv's live snapshot of a Linux stream against a cold ferros run did (2026-10-21), with the link counting frames and the core silent at a quarter of the clock.
/// The mux moves first, so the clock only ever slows on the way (SHARED1_D4 ÷ 6, 77 MHz) instead of passing through SHARED3_D1 undivided; each step waits for its busy bit (16).
fn ispfe_noc_clock(rep: &mut Vec<u8>) {
    const MUX: usize = CMU_TOP + 0x10BC;
    const DIV: usize = CMU_TOP + 0x18B4;
    let (m0, d0) = (rd(MUX), rd(DIV));
    let settle = |a: usize| {
        let t = crate::platform::cntpct() + crate::platform::cntfrq() / 1000;
        while rd(a) >> 16 & 1 == 1 && crate::platform::cntpct() < t {}
        rd(a) >> 16 & 1 == 0
    };
    wr(MUX, (m0 & !7) | 4);
    let mok = settle(MUX);
    wr(DIV, d0 & !0xF);
    let dok = settle(DIV);
    line(rep, alloc::format!("CMU_TOP ISPFE_NOC: mux G#{m0:X} -> G#{:X} ({}), divider G#{d0:X} -> G#{:X} ({}): PLL_SHARED1_D4 undivided, as Linux streams\n", rd(MUX), if mok { "settled" } else { "BUSY" }, rd(DIV), if dok { "settled" } else { "BUSY" }));
}


/// Whether the domain prepare call (the secure world's restore, SMC G#8200_0410 with 1) has been made this boot, by the `camera` switch's domain on (pd.rs `on`, the same call) or by `prepare_once`: a second one never returns (2026-10-21).
static PREPARED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The `camera` switch made the prepare call itself (pd.rs `on`, after the boot's gating saved the domain): `prepare_once` must not make it again.
pub fn mark_prepared() {
    PREPARED.store(true, core::sync::atomic::Ordering::Relaxed);
}

/// The prepare call itself, once per boot (`PREPARED`): for the `camera` switch when the domain was never gated (a switch on before the boot's gating at 16 s), as the harness's `fe_up` made it on October's cold boots.
pub fn prepare_once() -> Option<u64> {
    (!PREPARED.swap(true, core::sync::atomic::Ordering::Relaxed)).then(|| pd_prepare(PD_ISPFE_NEED_SMC))
}

/// The front end's clocks once its domain is on, as a camera open sets them (oracle capture 2026-10-19), with no PMU access: VDD_CAM to 600 mV, the ISPFE_NOC clock as Linux streams it, CMU_ISPFE's dividers, bus-clock mux, control word and every Q-channel requesting its clock, and SYSREG_ISPFE's two words. the harness's `fe_up`'s second half, now the `camera` switch's.
pub fn fe_clocks(rep: &mut Vec<u8>) {
    crate::flashlog::line("camera: VDD_CAM over ACPM");
    cam_rail(rep);
    crate::flashlog::line("camera: ISPFE_NOC clock");
    ispfe_noc_clock(rep);
    crate::flashlog::line("camera: CMU_ISPFE");
    wr(CMU_ISPFE + 0x1800, 3);
    wr(CMU_ISPFE + 0x1804, 1);
    wr(CMU_ISPFE + 0x0600, 0x10);
    wr(CMU_ISPFE + 0x0800, 0xF11F_F03F);
    let mut q = 0x301C;
    while q <= 0x30D0 {
        if q != 0x30C8 {
            wr(CMU_ISPFE + q, 2);
        }
        q += 4;
    }
    wr(SYSREG_ISPFE + 0x104, 0x3FF_FFFF);
    wr(SYSREG_ISPFE + 0x108, 0);
    line(rep, alloc::format!("CMU_ISPFE div G#{:X}/G#{:X} mux G#{:X} ctl G#{:X}; SYSREG_ISPFE G#{:X}; CSI link 1 version G#{:X}\n",
        rd(CMU_ISPFE + 0x1800), rd(CMU_ISPFE + 0x1804), rd(CMU_ISPFE + 0x600), rd(CMU_ISPFE + 0x800), rd(SYSREG_ISPFE + 0x104), rd(CSIS_LINK1 + 4)));
}

const ISPFE_SYSMMUS: [(usize, usize); 3] = [(0x1C11_0000, 0x213C), (0x1C15_0000, 0x2094), (0x1C19_0000, 0x2098)];
/// ISPFE core clock gate (CLK_CON_GAT_GOUT_BLK_ISPFE_UID_ISPFE_IPCLKPORT_CLK_ISPFE).
const ISPFE_CORE_GATE: usize = CMU_ISPFE + 0x20B8;

/// The front end's SYSMMUs in bypass (VM 0's translation off), so a bus address is a physical address, and its core clock on, for the `camera` switch, which fences the S2MPUs (the harness turned their protection off for every VID) to the camera's frames instead (s2mpu.rs `fence_cam`).
pub fn sysmmu_bypass(rep: &mut Vec<u8>) {
    for (m, gate) in ISPFE_SYSMMUS {
        let g = rd(CMU_ISPFE + gate);
        if !gate_open(g) {
            line(rep, alloc::format!("SYSMMU G#{m:X}: clock gated (G#{g:X}), left alone\n"));
            continue;
        }
        let (ctrl, vm) = (rd(m), rd(m + 0x8000));
        if vm & 1 != 0 {
            wr(m + 0x8000, vm & !1);
        }
        line(rep, alloc::format!("SYSMMU G#{m:X}: CTRL G#{ctrl:X} CTRL_VM0 G#{vm:X} -> G#{:X}\n", rd(m + 0x8000)));
    }
    let g = rd(ISPFE_CORE_GATE);
    if !gate_open(g) {
        wr(ISPFE_CORE_GATE, g | 1 << 20 | 1 << 21);
    }
    line(rep, alloc::format!("ISPFE core gate G#{g:X} -> G#{:X}\n", rd(ISPFE_CORE_GATE)));
}
