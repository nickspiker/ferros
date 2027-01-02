//! The cellular modem (Shannon S5300 over PCIe channel 0): what the cold boot needs, step by step (docs/oracle/MODEM-BOOT-RECON.md).
//!
//! Step 1 here: the images. `modem.bin` in the modem partition (modem_a on husky, modem_b on akita) begins with a TOC of 32-byte entries {name[12], file offset, CP load address, size, CRC, id}; BOOT is the ROM stage, MAIN/VSS/APM go over the boot channel, and the three NV sections come from per-unit files (efs nv_normal.bin / nv_protected.bin, modem_userdata replay_region.bin).
//! Nothing here prints NV contents: they are per-unit.

use alloc::vec::Vec;

/// One TOC entry.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub name: [u8; 12],
    pub offset: u32,
    pub load: u32,
    pub size: u32,
    pub crc: u32,
    pub id: u32,
}

impl Section {
    pub fn name(&self) -> &str {
        let n = self.name.iter().position(|&c| c == 0).unwrap_or(12);
        core::str::from_utf8(&self.name[..n]).unwrap_or("?")
    }
}

pub const MODEM_PART: &str = "modem";
pub const MODEM_BIN: &str = "/images/default/modem.bin";

/// Parse the TOC from the first block of modem.bin.
pub fn toc(first: &[u8]) -> Vec<Section> {
    let mut v = Vec::new();
    for e in first.chunks(32).take(32) {
        if e.len() < 32 || e[0] == 0 || !e[..12].iter().take_while(|&&c| c != 0).all(|&c| (32..127).contains(&c)) {
            break;
        }
        let w = |o: usize| u32::from_le_bytes([e[o], e[o + 1], e[o + 2], e[o + 3]]);
        let mut name = [0u8; 12];
        name.copy_from_slice(&e[..12]);
        v.push(Section { name, offset: w(12), load: w(16), size: w(20), crc: w(24), id: w(28) });
    }
    v
}

/// A line of the driver's report: the caller sends the report to its console (and the kernel's flash log carries a process's console).
fn line(rep: &mut Vec<u8>, s: alloc::string::String) {
    rep.extend_from_slice(s.as_bytes());
}

// ---------------------------------------------------------------------------
// The handover block: `struct t_handover_block_info` (modem_prj.h 179-196), G#A1 bytes at ap2cp_handover_block_info (IPC+G#82C), which cbd fills before the boot (`update_handover_block_info`, decoded from cbd's own symbols 2026-10-29; both captures show its memcpy first of all). It tells the CP which board it is in, so it can pick its RF configuration. Layout and sources, for a normal boot of a user build:
//   G#00 version 1 · G#04 project_id = cdt[0] (platform) · G#08 revision = `hwinfo` from hardware_config.json · G#0C major_id = cdt[3] · G#10 minor_id = cdt[4] · G#14 modem_sku = cdt[6] · G#18 modem_hw = cdt[7] · G#1C cpinfo0 = 0 (set only for factory boot modes) · G#20 cpinfo1 = 0 (set only after an EFS clear) · G#24 cpinfo2 = /chosen/config/modem_flag · G#28 rf_sub = cdt[8] · G#2C rf_config = `rfid` from hardware_config.json, else /chosen/plat/rfid · G#30, G#34, G#38 reserved = cdt[1], cdt[2], cdt[5] · G#3C reserved = 0 (user build) · G#40, G#50 cpid = /chosen/config/imei1, imei2 (16 bytes each) · G#60 cpsig = /mnt/vendor/persist/modem/cpsha (64 bytes), then a NUL.
// cdt[] is the bootconfig's `androidboot.cdt_hwid`, read by cbd as "0x%04x%02x%02x%04x%02x%02x%02x%02x%04x%08x". husky's radio build carries no hardware_config.json (its /images/default holds modem.bin, uecap, pw_token_db and confpack), so cbd's lookup finds nothing: revision stays 0 and rf_config comes from the device tree, as here.
// The block is assembled in place at a real boot by the kernel (its `modem::read_board`), while ABL's tree is still there: a RELOAD has no tree, and the IPC page keeps the block across reloads. cpsig is added by the ROM stage, which has the disk. The two IMEIs are this phone's identity: they go from ABL's device tree to the CP's own memory and are never printed, logged or stored.

const HANDOVER: usize = IPC + 0x82C;
const CPSHA: &str = "/modem/cpsha";

fn hex_digit(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

/// cpsig: the 64 bytes of persist's /modem/cpsha into the block (zero when the file is absent, as cbd leaves it), before the ROM boot.
fn handover_cpsig(rep: &mut Vec<u8>) {
    match crate::partfs::read_f2fs("persist", CPSHA) {
        Ok(v) if v.len() >= 64 => {
            for (i, &x) in v[..64].iter().enumerate() {
                wr8(HANDOVER + 0x60 + i, x);
            }
            wr8(HANDOVER + 0xA0, 0);
            line(rep, alloc::format!("handover block: version A#{}, cpsig from persist{CPSHA}\n", rd(HANDOVER)));
        }
        Ok(v) => line(rep, alloc::format!("handover block: persist{CPSHA} holds A#{} bytes, cpsig left zero\n", v.len())),
        Err(e) => line(rep, alloc::format!("handover block: {e}, cpsig left zero\n")),
    }
}

// ---------------------------------------------------------------------------
// Staged cold bring-up of the modem over PCIe channel 0 (MODEM-BOOT-RECON.md sections 1-3), ported from the working ch1 WiFi driver (payloads/pcie1, WIFI.md) with ch0's addresses and its own PHY branch (pcie-exynos-zuma-rc-cal.c 533-714).
// `diag modem sN` runs stages 0..=N in order, so a hang points at the stage that caused it:
// s0 read-only survey; s1 modem power-on by GPIO; s2 PHY; s3 root complex + link (Gen1 x1); s4 iATU, endpoint config, BAR0; s5 ROM boot (BOOT section from the flash, doorbell, boot_stage G#3FFF).

const PMU: u64 = 0x1546_0000;
const PD_HSI1_STATUS: u64 = 0x1546_2B04;
const PMU_PCIE0: u64 = PMU + 0x3EC4;
const CMU_HSI1: usize = 0x1200_0000;
const SYSREG_HSI1: usize = 0x1202_0000;
const GPIO_HSI1: usize = 0x1204_0000;
const SYSMMU_HSI1: usize = 0x1206_0000;
const S2MPU_HSI1: usize = 0x1209_0000;
const ELBI: usize = 0x1210_0000;
const SOC: usize = 0x1211_0000;
const PCS: usize = 0x1212_0000;
const UDBG: usize = 0x1213_0000;
const PHY: usize = 0x1214_0000;
const DBI: usize = 0x1240_0000;
const ATU: usize = DBI + 0x30_0000;
const CFG: usize = 0x40FF_E000;
/// The memory window: CPU G#4000_0000 = bus G#14E0_0000; the CP's doorbell (EP BAR0) is bus G#14E6_0000 = CPU G#4006_0000.
const MEM_CPU: u32 = 0x4000_0000;
const MEM_BUS: u32 = 0x14E0_0000;
const DOORBELL_BUS: u32 = 0x14E6_0000;
/// komodo's BAR0, bus and CPU address alike.
const KOMODO_BAR0: u32 = 0x4040_0000;
/// The doorbell's CPU address, as s51xx_pcie_probe derives it: window start + (G#14E6_0000 - BAR0's readback). Linux ends up at G#4006_0000 (the census of 2026-10-19 saw the G#1_0000 write there). Set by stage 4.
static DOORBELL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0x4006_0000);
const GPIO_ALIVE: usize = 0x154D_0000;
/// Shared memory (zuma-rmem.dtsi): the IPC region and the MSI / boot-register page.
pub const IPC: usize = 0xEA40_0000;
/// Inside the TX ring's span, so Normal non-cacheable (kernel cachemap.rs `MODEM_TX_NC`): written before the ring is in use, and ordered before the doorbell by `rom_boot`'s `dsb sy`.
const ROM_IMG: usize = IPC + 0x1_0000;
const MSI_PAGE: usize = 0xF620_0000;
const BOOT_STAGE: usize = MSI_PAGE + 0x10;

/// CMU_HSI1 gates on the ch0 path (cmucal-sfr.c): read before anything in HSI1 is touched (an access to a gated block hangs the core).
const HSI1_GATES: [(&str, usize); 14] = [
    ("phy_apb", 0x2094), ("dbi_aclk", 0x2068), ("mstr_aclk", 0x206C), ("subctrl_apb", 0x2074), ("slv_aclk", 0x2070), ("ia_clk", 0x209C),
    ("phy_refclk", 0x208C), ("gpio_pclk", 0x205C), ("uasc_dbi", 0x20D8), ("uasc_slv", 0x20E0), ("udbg_apb", 0x2090), ("sysmmu", 0x204C), ("ssmt_aclk", 0x20C8), ("ssmt_pclk", 0x20CC),
];

// Registers and shared memory by address (hw.rs): the modem's DRAM windows directly, a register through its hardware grant.
fn rd(a: usize) -> u32 {
    crate::hw::rd(a)
}
fn wr(a: usize, v: u32) {
    crate::hw::wr(a, v)
}
fn set(a: usize, bits: u32) {
    wr(a, rd(a) | bits)
}
fn clr(a: usize, bits: u32) {
    wr(a, rd(a) & !bits)
}
fn now() -> u64 {
    crate::hw::now()
}
fn us(n: u64) {
    let t = now() + crate::hw::freq() / 1_000_000 * n;
    while now() < t {}
}
/// A wait of `n` ms that gives the core away (the kernel pets the watchdogs; a busy wait would only hold a core).
fn ms(n: u64) {
    ferros_sys::sleep_until(now() + crate::hw::freq() / 1000 * n);
}
/// The step of every wait on the link that lasts longer than a few microseconds, 2^-13 s (122 us), the core given away meanwhile: the link's resume takes 77 us to L0, 100 us to the PLL's lock and 6.75 ms to the PHY's offset calibration (measured on the Pro, 2026-10 and 11), and every one of those waits spun the core in `us(10)` until 2026-11-17, 5 to 7 ms of an A715 at each resume while a Photon scroll needed every A715 it had. Linux waits the same lines by polling too (no interrupt says the PHY locked or the link trained), from a kworker the scheduler may preempt.
fn nap() {
    ferros_sys::sleep_until(now() + (crate::hw::freq() >> 13));
}
fn since_us(t0: u64) -> u64 {
    (now() - t0) * 1_000_000 / crate::hw::freq()
}
/// Poll `(rd(a) & mask) == want` every `nap` for at most `max_us`; the microseconds it took.
fn poll(a: usize, mask: u32, want: u32, max_us: u64) -> Option<u64> {
    let t0 = now();
    loop {
        if rd(a) & mask == want {
            return Some(since_us(t0));
        }
        if since_us(t0) > max_us {
            return None;
        }
        nap();
    }
}
fn kv(rep: &mut Vec<u8>, k: &str, v: u32) {
    line(rep, alloc::format!("{k} G#{v:X}\n"));
}
fn gate_open(v: u32) -> bool {
    !(v & (1 << 20) != 0 && v & (1 << 21) == 0)
}

/// One of the CP's lines, by its place in `PADS`: where it sits differs by board.
#[derive(Clone, Copy)]
struct Pad(usize);
impl Pad {
    /// The line's GPIO pad on this board: bank base (CON at +0, DAT +4, PUD +8, DRV +C) and pin.
    fn at(self) -> (usize, u32) {
        PADS[ferros_sys::komodo() as usize][self.0]
    }
    fn func(self, f: u32) {
        let (bank, pin) = self.at();
        let c = rd(bank);
        wr(bank, (c & !(0xF << (pin * 4))) | (f & 0xF) << (pin * 4));
    }
    fn pud(self, p: u32) {
        let (bank, pin) = self.at();
        let c = rd(bank + 8);
        wr(bank + 8, (c & !(0xF << (pin * 4))) | (p & 0xF) << (pin * 4));
    }
    fn level(self, high: bool) {
        let (bank, pin) = self.at();
        if high { set(bank + 4, 1 << pin) } else { clr(bank + 4, 1 << pin) }
    }
    /// Output at `high`: level first, then direction, so it never glitches.
    fn out(self, high: bool) {
        self.level(high);
        self.func(1);
    }
    fn get(self) -> bool {
        let (bank, pin) = self.at();
        rd(bank + 4) & (1 << pin) != 0
    }
}
// MODEM-BOOT-RECON.md section 1 table.
const GPH0: usize = GPIO_HSI1;
const GPH1: usize = GPIO_HSI1 + 0x20;
const GPA0: usize = GPIO_ALIVE;
const GPA6: usize = GPIO_ALIVE + 0xA0;
const GPA7: usize = GPIO_ALIVE + 0xC0;
/// komodo's banks (zumapro-board-cp-s5400-sit.dtsi; places from pinctrl-gs.c's zumapro tables): three in PERIC0, one in PERIC1, the far alive bank.
/// None of those blocks is granted here: the kernel holds them and lets this driver reach its own pins in them (crate::hw `line_bank`, kernel modem.rs `line_word`).
const K_GPP8: usize = 0x1084_0100;
const K_GPP12: usize = 0x1084_0180;
const K_GPP16: usize = 0x1084_0220;
const K_GPP21: usize = 0x10C4_0040;
const K_GPA5: usize = 0x154E_0000;
/// Every line's pad, husky's and akita's first (the S5300), then komodo's (the S5400), in the order of the names below.
/// The S5300 has no partial reset line: its place holds no register, and a use of it there stops the driver ("no grant holds register").
const PADS: [[(usize, u32); 14]; 2] = [
    [(GPH1, 2), (GPH1, 7), (GPH1, 1), (GPH1, 0), (GPH0, 2), (GPH0, 3), (GPA0, 2), (GPA0, 1), (GPA6, 4), (GPA6, 5), (GPA7, 0), (GPH0, 0), (GPH0, 1), (0, 0)],
    [(K_GPP12, 2), (K_GPP12, 3), (K_GPP16, 3), (K_GPP16, 2), (K_GPP16, 0), (K_GPP16, 1), (K_GPP8, 3), (GPA7, 3), (K_GPA5, 0), (K_GPA5, 1), (K_GPA5, 2), (GPH0, 0), (GPH0, 1), (K_GPP21, 6)],
];
const CP_PWR: Pad = Pad(0);
const NRESET: Pad = Pad(1);
const CP_WRST_N: Pad = Pad(2);
const AP_ACTIVE: Pad = Pad(3);
const AP2CP_WAKEUP: Pad = Pad(4);
const DUMP_NOTI: Pad = Pad(5);
const PM_WRST_N: Pad = Pad(6);
const CP2AP_WRST_N: Pad = Pad(7);
const PS_HOLD: Pad = Pad(8);
const CP2AP_WAKEUP: Pad = Pad(9);
const PHONE_ACTIVE: Pad = Pad(10);
const PERST: Pad = Pad(11);
const CLKREQ: Pad = Pad(12);
/// komodo alone: AP2CP_PARTIAL_RST_N, which Linux drives high at every power-on (modem_ctrl_s5100.c `power_on_cp`).
const PARTIAL_RST_N: Pad = Pad(13);

fn cp2ap(rep: &mut Vec<u8>, at: &str) {
    line(rep, alloc::format!("{at}: PS_HOLD {} CP_WRST_N {} WAKEUP {} PHONE_ACTIVE {}\n", PS_HOLD.get() as u8, CP2AP_WRST_N.get() as u8, CP2AP_WAKEUP.get() as u8, PHONE_ACTIVE.get() as u8));
}

/// Stage 0: what the cold boot left, read only. Returns false when HSI1 is not powered or its gates are closed (nothing further is safe).
fn survey(rep: &mut Vec<u8>) -> bool {
    // The PMU power-domain status word is a plain read: EL3's priv-reg read refuses it (-22, measured here and on pd_ispfe / pd_hsi1 in amp.rs).
    let pd = rd(PD_HSI1_STATUS as usize);
    kv(rep, "pd_hsi1.status", pd);
    if pd & 1 == 0 {
        line(rep, alloc::format!("HSI1 not powered: stopping\n"));
        return false;
    }
    let mut all = true;
    let mut s = alloc::string::String::from("cmu_hsi1:");
    for (n, off) in HSI1_GATES {
        let v = rd(CMU_HSI1 + off);
        all &= gate_open(v);
        s.push_str(&alloc::format!(" {n} G#{v:X}"));
    }
    s.push('\n');
    line(rep, s);
    kv(rep, "pmu.pcie0", rd(PMU_PCIE0 as usize));
    if !all {
        line(rep, alloc::format!("a gate on the ch0 path is closed: stopping before any HSI1 register is read\n"));
        return false;
    }
    line(rep, alloc::format!("gph0 CON G#{:X} DAT G#{:X} | gph1 CON G#{:X} DAT G#{:X}\n", rd(GPH0), rd(GPH0 + 4), rd(GPH1), rd(GPH1 + 4)));
    line(rep, alloc::format!("gpa0 CON G#{:X} DAT G#{:X} | gpa6 CON G#{:X} DAT G#{:X} | gpa7 CON G#{:X} DAT G#{:X}\n", rd(GPA0), rd(GPA0 + 4), rd(GPA6), rd(GPA6 + 4), rd(GPA7), rd(GPA7 + 4)));
    cp2ap(rep, "cp2ap");
    kv(rep, "s2mpu_hsi1.version", rd(S2MPU_HSI1 + 0x60));
    kv(rep, "s2mpu_hsi1.prot_en", rd(S2MPU_HSI1 + 0x0));
    kv(rep, "sysmmu_hsi1.ctrl", rd(SYSMMU_HSI1));
    // ELBI and DBI only where they answer: the PHY powered (UDBG G#C700 bit 1 clear, `phy`'s ch0 enable), whatever its isolation.
    // Isolated and powered down they do not: the cellular switch off then on (husky, 2026-12-16) left the PHY so (`off`: `phy_pwrdn`, then the isolation), and the next start's read of ELBI G#2C8 stalled the kernel's core until the watchdog (the boot after named it: the core's last register access G#1210_02C8, platform.rs `note_mmio`).
    // Measured later that day (docs/KERNEL.md "A stalled register access"): with the PHY powered down ELBI and DBI answered every time, isolated or not, and the driver as it was did not freeze in four rounds, so that reading of the freeze is not proven. ELBI answered with a different word each read there, which is reason enough not to read it.
    // Android's suspended link leaves the PHY powered down with its isolation released (the jump of 2026-11-15: PMU G#4C1, C700 G#2), where an ELBI read stalled the bus (the first jump the modem ran on, 2026-11-01, the APM watchdog).
    let pll = rd(UDBG + 0xC700);
    kv(rep, "udbg.c700", pll);
    if pll & 2 == 0 {
        kv(rep, "elbi.ltssm", rd(ELBI + 0x2C8));
        kv(rep, "dbi.id", rd(DBI));
    } else {
        line(rep, alloc::format!("ELBI/DBI not read: the PHY powered down\n"));
    }
    kv(rep, "boot_stage", rd(BOOT_STAGE));
    true
}

/// Stage 1: power the CP from off (modem_ctrl_s5100.c power_on_cp: clear boot_stage, AP_ACTIVE 1, DUMP_NOTI 0, zero the message words, then gpio_power_off_cp and gpio_power_offon_cp with their delays), then, when `watch` (stage 1 run alone), 3 s of the CP's pins, every change logged.
/// A bring-up waits for nothing here, as Linux does: power_on_cp reads PS_HOLD only to print it (print_mc_state), returns 57 ms after it starts, and register_pcie's link is up 250 ms later (the Linux log: power_on_cp 6.364 s, CP_WRST_N high 6.421 s, the endpoint enumerated 6.671 s); `up` keeps its 200 ms sleep.
/// PS_HOLD never reads high on husky, before the ROM stage or after INIT_END (the Pro, 2026-11-12: `+A#0 ms: PS_HOLD 0`, and 0 at every later look), so the bring-up's watch "until PS_HOLD rises" (2026-11-11) always ran its full 3 s: the link came up 3533 ms after power-on where Linux takes about 310.
fn power_on(rep: &mut Vec<u8>, watch: bool) {
    wr(BOOT_STAGE, 0);
    for p in [CP2AP_WRST_N, PS_HOLD, CP2AP_WAKEUP, PHONE_ACTIVE] {
        p.func(0);
        p.pud(0);
    }
    PM_WRST_N.func(1);
    AP_ACTIVE.out(true);
    DUMP_NOTI.out(false);
    if ferros_sys::komodo() {
        PARTIAL_RST_N.out(true);
    }
    wr(IPC + 0x800, 0);
    wr(IPC + 0x804, 0);
    // Off: WAKEUP pulse, then everything low.
    AP2CP_WAKEUP.out(true);
    ms(10);
    AP2CP_WAKEUP.out(false);
    NRESET.out(false);
    CP_WRST_N.out(false);
    CP_PWR.out(false);
    ms(30);
    PM_WRST_N.out(false);
    ms(50);
    // On.
    PM_WRST_N.out(true);
    ms(10);
    CP_PWR.out(true);
    ms(10);
    if ferros_sys::komodo() {
        line(rep, alloc::format!("S5910 on_seq: acknowledged G#{:X} of G#F\n", s5910_on_seq()));
    }
    NRESET.out(true);
    ms(10);
    CP_WRST_N.out(true);
    line(rep, alloc::format!("after the sequence: gph0 CON G#{:X} DAT G#{:X} | gph1 CON G#{:X} DAT G#{:X} | gpa0 CON G#{:X} DAT G#{:X}\n", rd(GPH0), rd(GPH0 + 4), rd(GPH1), rd(GPH1 + 4), rd(GPA0), rd(GPA0 + 4)));
    line(rep, alloc::format!("AP2CP now: CP_PWR {} NRESET {} CP_WRST_N {} AP_ACTIVE {} PM_WRST_N {} WAKEUP {} DUMP_NOTI {}\n", CP_PWR.get() as u8, NRESET.get() as u8, CP_WRST_N.get() as u8, AP_ACTIVE.get() as u8, PM_WRST_N.get() as u8, AP2CP_WAKEUP.get() as u8, DUMP_NOTI.get() as u8));
    if !watch {
        return cp2ap(rep, "after power-on");
    }
    let t0 = now();
    let mut last = 0xFFu8;
    while since_us(t0) < 3_000_000 {
        let s = PS_HOLD.get() as u8 | (CP2AP_WRST_N.get() as u8) << 1 | (CP2AP_WAKEUP.get() as u8) << 2 | (PHONE_ACTIVE.get() as u8) << 3;
        if s != last {
            line(rep, alloc::format!("+A#{} ms: PS_HOLD {} CP_WRST_N {} WAKEUP {} PHONE_ACTIVE {}\n", since_us(t0) / 1000, s & 1, (s >> 1) & 1, (s >> 2) & 1, (s >> 3) & 1));
            last = s;
        }
        us(1000);
    }
}

/// `diag modem off`, and the cellular switch turned off (kernel service.rs `radio_down`, 2026-11-13): the link's AP side down, then the CP powered down, the first half of `power_on` (the WAKEUP pulse, NRESET, CP_WRST_N, CP_PWR and PM_WRST_N low). Android's power_off_cp in the same order: pcie_clean_dislink (s5100_poweroff_pcie: the link down, the PHY powered down), then gpio_power_off_cp, CP_PWR low dropping the modem PMIC's power-on.
/// The link's side here is PERST low, the PHY's power-down (`phy_pwrdn`) and the PMU's PHY isolation, never the controller's ELBI or DBI: this runs in a fresh process that does not know whether the last driver had suspended the link (its PHY down), and an ELBI access with the PHY down stalls the core. A PHY already isolated (a cold boot, or an `off` before this one) is left as it is.
pub fn off(rep: &mut Vec<u8>) {
    PERST.out(false);
    let iso = rd(PMU_PCIE0 as usize);
    if iso & 1 == 1 {
        phy_pwrdn();
        let r = crate::hw::priv_rmw(PMU_PCIE0, 1, 0);
        line(rep, alloc::format!("PCIe ch0: PERST low, PHY powered down, PMU isolation set (ret G#{r:X})\n"));
    } else {
        line(rep, alloc::format!("PCIe ch0: PERST low, PHY already isolated (PMU G#{iso:X})\n"));
    }
    AP2CP_WAKEUP.out(true);
    ms(10);
    AP2CP_WAKEUP.out(false);
    NRESET.out(false);
    CP_WRST_N.out(false);
    CP_PWR.out(false);
    ms(30);
    PM_WRST_N.out(false);
    AP_ACTIVE.out(false);
    line(rep, alloc::format!("CP off: CP_PWR {} NRESET {} CP_WRST_N {} PM_WRST_N {}; PS_HOLD {}\n", CP_PWR.get() as u8, NRESET.get() as u8, CP_WRST_N.get() as u8, PM_WRST_N.get() as u8, PS_HOLD.get() as u8));
}

/// Stage 2: PHY. Pins (PERST low, CLKREQ function 2 pull-up), SOC+G#4000 = G#15, PMU PHY isolation released, the ch0 power-down clear, then the ch0 PHY configuration with its lock polls (logged, not fatal, as Linux does).
fn phy(rep: &mut Vec<u8>) {
    PERST.out(false);
    CLKREQ.func(2);
    CLKREQ.pud(3);
    let r = crate::hw::priv_rmw(PMU_PCIE0, 1, 1);
    kv(rep, "pmu.pcie0 isolation release ret", r as u32);
    wr(SOC + 0x4000, 0x15);
    // phy_all_pwrdn_clear, ch0 branch.
    clr(UDBG + 0xC700, 1 << 1);
    us(100);
    clr(PHY + 0x600, 3 << 4);
    wr(PHY + 0x00C, 0);
    wr(PHY + 0x928, 0x55);
    wr(PHY + 0x580, 0x02);
    wr(PHY + 0x208, 0);
    wr(PHY + 0x228, 0);
    for off in [0x1044, 0x1048, 0x104C, 0x1050, 0x185C, 0x2044, 0x2048, 0x204C, 0x2050, 0x285C] {
        wr(PHY + off, 0);
    }
    us(10);
    // exynos_pcie_rc_pcie_phy_config, ch0 branch.
    wr(PHY + 0x32C, 0x3);
    clr(UDBG + 0xC710, 1 << 1);
    clr(UDBG + 0xC700, 1 << 1);
    match poll(UDBG + 0xC704, 1 << 3, 1 << 3, 100_000) {
        Some(t) => line(rep, alloc::format!("ext_pll_lock after A#{t} us\n")),
        None => line(rep, alloc::format!("ext_pll_lock TIMEOUT (G#{:X})\n", rd(UDBG + 0xC704))),
    }
    clr(SOC + 0x4004, 1 << 2);
    set(SOC + 0x4004, 0x3 << 4);
    // The controller's three interrupt enables cleared here, the first ELBI access of a start, and not at the top as before: there the PHY may still be powered down (after `off`), where ELBI stalls the core (`survey`).
    for off in [0x10, 0x14, 0x18] {
        wr(ELBI + off, 0);
    }
    wr(ELBI + 0x080, 0x4);
    wr(ELBI + 0x3A4, 0xF);
    wr(ELBI + 0x3A4, 0xD);
    us(10);
    wr(ELBI + 0x3A4, 0xF);
    us(10);
    for v in [1u32, 0] {
        wr(ELBI + 0x1404, v);
        wr(ELBI + 0x1408, v);
        wr(ELBI + 0x1400, v);
    }
    wr(ELBI + 0x3D8, 1);
    const COMMON: &[(usize, u32)] = &[
        (0x0000, 0x88), (0x001C, 0x66), (0x01F4, 0x00), (0x0510, 0x81), (0x0514, 0x59), (0x051C, 0x11), (0x062C, 0x0E), (0x0644, 0x22), (0x0688, 0x03), (0x06D4, 0x28), (0x0788, 0x64), (0x078C, 0x64), (0x0790, 0x50), (0x0794, 0x50), (0x0944, 0x05), (0x0948, 0x05), (0x094C, 0x05), (0x0950, 0x05),
        (0x0590, 0x02), (0x07F8, 0xB0), (0x0730, 0x08), (0x0344, 0xC0), (0x0040, 0x04), (0x0204, 0x03), (0x02D4, 0x1F), (0x0358, 0x10), (0x0018, 0x01),
        (0x0514, 0x5B), (0x0608, 0x0C), (0x060C, 0x0F), (0x0610, 0x0F), (0x0614, 0x0F), (0x0618, 0x0F), (0x0510, 0x80), (0x0688, 0x03), (0x0644, 0x23), (0x0624, 0x11), (0x0630, 0x0F), (0x06D0, 0x53),
    ];
    for &(off, v) in COMMON {
        wr(PHY + off, v);
    }
    const LANE: &[(usize, u32)] = &[
        (0x1140, 0x04), (0x1144, 0x04), (0x1148, 0x04), (0x114C, 0x02), (0x1150, 0), (0x1154, 0), (0x1158, 0), (0x115C, 0), (0x12CC, 0x1C), (0x12DC, 0x6C), (0x130C, 0x29), (0x13B4, 0x2F), (0x1A64, 0x05), (0x1A68, 0x05), (0x1A84, 0x05), (0x1A88, 0x05), (0x1A98, 0), (0x1A9C, 0), (0x1AA8, 0x07), (0x1AB8, 0), (0x1ABC, 0), (0x1AF8, 0x90), (0x1B34, 0x03), (0x1BB0, 0x03), (0x1BB4, 0x03), (0x1BC0, 0x06), (0x1BC4, 0x06), (0x1BE8, 0x01), (0x1BF8, 0x04), (0x1C98, 0), (0x1CA4, 0x81),
    ];
    // Two lanes, lane n at +n·G#1000.
    for lane in 0..2 {
        for &(off, v) in LANE {
            wr(PHY + lane * 0x1000 + off, v);
        }
    }
    const PCSCFG: &[(usize, u32)] = &[(0x190, 0x100B_0604), (0x154, 0x0007_00D5), (0x100, 0x1640_0000), (0x104, 0x0860_0000), (0x114, 0x1850_0000), (0x124, 0x6070_0000), (0x174, 0x7), (0x178, 0x100), (0x17C, 0x10)];
    for &(off, v) in PCSCFG {
        wr(PCS + off, v);
    }
    wr(ELBI + 0x1404, 1);
    us(10);
    wr(ELBI + 0x1408, 1);
    wr(ELBI + 0x1400, 1);
    for (name, off, bit) in [("pll_lock", 0xA80usize, 0u32), ("cdr_lock", 0x15C0, 4), ("ofs_cal", 0x140C, 7)] {
        match poll(PHY + off, 1 << bit, 1 << bit, 100_000) {
            Some(t) => line(rep, alloc::format!("{name} after A#{t} us\n")),
            None => line(rep, alloc::format!("{name} TIMEOUT (G#{:X})\n", rd(PHY + off))),
        }
    }
    let v = rd(UDBG + 0xC710);
    wr(UDBG + 0xC710, (v & !(3 << 8)) | 3 << 8);
    wr(PHY + 0x32C, 0);
    wr(ELBI + 0x1078, 1);
}

/// Stage 3: root complex setup, PERST, LTSSM to L0 at Gen1 x1 (exynos_pcie_rc_establish_link; the ch1 port in payloads/pcie1 stage 2 with ch0's PMU and UDBG differences).
fn link(rep: &mut Vec<u8>) -> bool {
    link_at(rep, 1, 1)
}

/// `speed` = 1 or 3 (LNKCAP/LNKCTL2 target speed), `lanes` = 1 or 2. The ROM stage trains at Gen1 x1; after the CP jumps to the image it pulled, its endpoint comes back as Gen3 x2 and will not train at Gen1 x1 (measured 2026-10-20: eight attempts bounce POLL_ACTIVE <-> POLL_CONFIG, DL Link Active never sets).
fn link_at(rep: &mut Vec<u8>, speed: u32, lanes: u32) -> bool {
    let r = crate::hw::priv_rmw(PMU_PCIE0, 0x400, 0x400);
    kv(rep, "pmu.pcie0 bit10 ret", r as u32);
    clr(UDBG + 0xC800, 3 << 5);
    wr(PHY + 0x32C, 0);
    wr(DBI + 0x890, 0x1_2000);
    PERST.out(true);
    ms(18);
    set(ELBI + 0x3BC, 0x11);
    wr(ELBI + 0x3A0, 0x2);
    wr(ELBI + 0x074, 1);
    clr(ELBI + 0x3A8, 0xFFF);
    wr(ELBI + 0x474, 1);
    wr(ELBI + 0x1078, 1);
    // dw_pcie_setup_rc, Gen1 x1.
    set(DBI + 0x8BC, 1);
    let v = rd(DBI + 0xA0);
    wr(DBI + 0xA0, (v & !0xF) | speed);
    let v = rd(DBI + 0x7C);
    wr(DBI + 0x7C, (v & !0xF) | speed);
    // PORT_LINK_CONTROL's link mode is a mask, not a count (dw_pcie_setup): 1 lane = 1, 2 lanes = 3.
    let mode = if lanes >= 2 { 3 } else { 1 };
    let v = rd(DBI + 0x710);
    wr(DBI + 0x710, (v & !((1 << 7) | (0x3F << 16))) | (1 << 5) | (mode << 16));
    let v = rd(DBI + 0x80C);
    wr(DBI + 0x80C, (v & !(0x1F << 8)) | (lanes << 8));
    wr(DBI + 0x10, 4);
    wr(DBI + 0x14, 0);
    let v = rd(DBI + 0x3C);
    wr(DBI + 0x3C, (v & !(0xFF << 8)) | (1 << 8));
    let v = rd(DBI + 0x18);
    wr(DBI + 0x18, (v & 0xFF00_0000) | 0x00FF_0100);
    let v = rd(DBI + 0x4);
    wr(DBI + 0x4, (v & !0xFFFF) | 0x107);
    wr(DBI + 0x10, 0);
    let v = rd(DBI + 0x8);
    wr(DBI + 0x8, (v & 0xFFFF) | (0x0604 << 16));
    clr(DBI + 0x8BC, 1);
    // exynos_pcie_setup_rc.
    wr(DBI + 0x8BC, 1);
    wr(DBI, 0xECED_144D);
    let v = rd(DBI + 0x7C);
    wr(DBI + 0x7C, (v & !((7 << 15) | 0xF)) | 0x3_8000 | speed);
    wr(DBI + 0xB40, 0x1A);
    wr(DBI + 0xB44, 0xEA);
    wr(DBI + 0x44, 0);
    let v = rd(DBI + 0x98);
    wr(DBI + 0x98, (v & !0xF) | 5);
    // IO coherency as Linux sets it (exynos_pcie_rc_set_iocc).
    wr(DBI + 0x8E8, 0x1010_1010);
    let v = rd(SYSREG_HSI1 + 0x704);
    wr(SYSREG_HSI1 + 0x704, (v & !3) | 3);
    clr(ELBI + 0xC00, 1 << 2);
    wr(ELBI + 0xC04, 0xFFFF_FFFF);
    wr(ELBI + 0xC08, 0xFFFF_FFFF);
    set(ELBI + 0xC00, 3);
    kv(rep, "dbi.id", rd(DBI));
    wr(ELBI + 0x054, 1);
    let t0 = now();
    let mut last = 0xFFu32;
    let mut l0 = false;
    let mut trace = alloc::string::String::from("ltssm:");
    while since_us(t0) < 100_000 {
        let s = rd(ELBI + 0x2C8) & 0x3F;
        if s != last {
            trace.push_str(&alloc::format!(" G#{s:X}"));
            last = s;
        }
        if s == 0x11 {
            l0 = true;
            break;
        }
        nap();
    }
    trace.push('\n');
    line(rep, trace);
    line(rep, alloc::format!("{} after A#{} us; link status G#{:X}\n", if l0 { "LINK UP (L0)" } else { "no L0" }, since_us(t0), rd(DBI + 0x80)));
    l0
}

fn cfg_rd(off: usize) -> u32 {
    wr(ELBI + 0x074, 1);
    let v = rd(CFG + off);
    wr(ELBI + 0x074, 0);
    v
}
fn cfg_wr(off: usize, v: u32) {
    wr(ELBI + 0x074, 1);
    wr(CFG + off, v);
    wr(ELBI + 0x074, 0);
}

/// Stage 4: iATU (CFG0 to bus 1, MEM CPU G#4000_0000 -> bus G#14E0_0000), the CP's config space (expect vendor G#144D), BAR0 = the doorbell's bus address, the bridge window, memory + bus master, and the CP's MSI pointed at the MSI page (s51xx_pcie_probe; MSI capability at G#50).
fn endpoint(rep: &mut Vec<u8>) -> bool {
    for (off, v) in [(0x08usize, CFG as u32), (0x0C, 0), (0x10, CFG as u32 + 0x1FFF), (0x14, 0x0100_0000), (0x18, 0), (0x00, 0x4), (0x04, 0x8000_0000)] {
        wr(ATU + off, v);
    }
    // komodo's memory window is the same on both sides (zumapro-pcie.dtsi `ranges`: CPU G#4000_0000 = bus G#4000_0000), husky's is not.
    let komodo = ferros_sys::komodo();
    let mem_bus = if komodo { MEM_CPU } else { MEM_BUS };
    for (off, v) in [(0x200usize, 0u32), (0x208, MEM_CPU), (0x20C, 0), (0x210, MEM_CPU + 0x00FE_FFFF), (0x214, mem_bus), (0x218, 0), (0x204, 0x8000_0000)] {
        wr(ATU + off, v);
    }
    // The CP's endpoint may not answer configuration at once after the link trains: all ones until it does. Up to 256 ms (2026-10-24 night: G#FFFFFFFF 113 µs after L0, twice).
    let t0 = now();
    let mut id = cfg_rd(0);
    while id == 0xFFFF_FFFF && since_us(t0) < 256_000 {
        ms(1);
        id = cfg_rd(0);
    }
    line(rep, alloc::format!("config answered after A#{} us\n", since_us(t0)));
    kv(rep, "cp.vendor_device", id);
    if id & 0xFFFF != 0x144D {
        line(rep, alloc::format!("not the Samsung CP: stopping\n"));
        return false;
    }
    let db = if komodo {
        // The S5400's BAR0 is a real one, 64 bits and 64 KiB, and the tree names no doorbell address (`pci_db_addr` 0): the doorbell is BAR0's start, where the bus puts it (s51xx_pcie.c, its second branch). Placed where Linux's allocator put it on this device (dmesg of 2026-12-15: "BAR 0: assigned [mem G#40400000-G#4040ffff 64bit]").
        cfg_wr(0x10, KOMODO_BAR0);
        cfg_wr(0x14, 0);
        let bar = cfg_rd(0x10);
        kv(rep, "cp.bar0 readback", bar);
        if bar & !0xF != KOMODO_BAR0 {
            line(rep, alloc::format!("BAR0 did not take its address: stopping\n"));
            return false;
        }
        // Bridge memory window G#4000_0000..G#404F_FFFF.
        wr(DBI + 0x20, (KOMODO_BAR0 & 0xFFF0_0000) | (MEM_CPU >> 16));
        KOMODO_BAR0 as usize
    } else {
        cfg_wr(0x10, DOORBELL_BUS);
        let bar = cfg_rd(0x10);
        kv(rep, "cp.bar0 readback", bar);
        // Bridge memory window around bus G#14E0_0000..G#14EF_FFFF.
        wr(DBI + 0x20, (MEM_BUS + 0x000F_0000) | (MEM_BUS >> 16));
        MEM_CPU as usize + (DOORBELL_BUS - (bar & !0xF)) as usize
    };
    DOORBELL.store(db, core::sync::atomic::Ordering::Relaxed);
    kv(rep, "doorbell at", db as u32);
    let cmd = cfg_rd(0x4);
    cfg_wr(0x4, cmd | 0x6);
    // MSI capability (s51xx: control G#50, address G#54, data G#58): the MSI page, 4 vectors, enabled; the RC's receiver at the same address.
    let msi = cfg_rd(0x50);
    kv(rep, "cp.msi_cap", msi);
    if msi & 0xFF == 0x05 {
        cfg_wr(0x54, MSI_PAGE as u32);
        cfg_wr(0x58, 0);
        cfg_wr(0x50, (msi & !(7 << 20)) | (2 << 20) | (1 << 16));
    }
    wr(DBI + 0x820, MSI_PAGE as u32);
    wr(DBI + 0x824, 0);
    wr(DBI + 0x828, 0xFFFF_FFFF);
    wr(DBI + 0x82C, 0);
    kv(rep, "cp.command", cfg_rd(0x4));
    true
}

/// Stage 5: the ROM boot (start_normal_boot + set_cp_rom_boot_img): the CP reaches AP memory through the kernel's fence on HSI1 (the shared-memory windows), BOOT section from modem.bin into G#EA41_0000, the control words and magic G#BDBD, the image address/size into the MSI page, doorbell G#1_0000, poll boot_stage for G#3FFF.
fn rom_boot(rep: &mut Vec<u8>) {
    // The CP reaches AP memory through HSI1's S2MPU, which the kernel fences to the shared-memory windows before this driver starts (kernel s2mpu::fence_modem); this driver may read it, never write it (2026-11-04: it turned protection off here until then). G#58 is the per-VID protection status.
    kv(rep, "s2mpu_hsi1.prot (the kernel's fence)", rd(S2MPU_HSI1 + 0x58));
    let mut m = match crate::partfs::mount(MODEM_PART) {
        Ok(m) => m,
        Err(e) => return line(rep, alloc::format!("{e}\n")),
    };
    let ino = match m.open(MODEM_BIN) {
        Ok(i) => i,
        Err(e) => return line(rep, alloc::format!("{e}\n")),
    };
    // The TOC is the image's first block; each stage's section is then read whole from where the TOC puts it, whatever its size (until 2026-12-26 the first G#18000 bytes were read and BOOT had to lie in them, which komodo's does not).
    let mut first = alloc::vec![0u8; 4096];
    if let Err(e) = m.read(&ino, 0, &mut first) {
        return line(rep, alloc::format!("{e}\n"));
    }
    let sections = toc(&first);
    let mut names = alloc::string::String::from("TOC:");
    for s in &sections {
        names.push_str(&alloc::format!(" {} G#{:X}+G#{:X}", s.name(), s.offset, s.size));
    }
    names.push('\n');
    line(rep, names);
    let Some(boot) = sections.iter().find(|s| s.name() == "BOOT") else {
        return line(rep, alloc::format!("no BOOT in the TOC\n"));
    };
    let mut img = alloc::vec![0u8; boot.size as usize];
    if let Err(e) = m.read(&ino, boot.offset as u64, &mut img) {
        return line(rep, alloc::format!("{e}\n"));
    }
    // The S5300's ROM takes BOOT whole, done at G#3FFF.
    // The S5400's takes two images in turn, each at the same place (modem_ctrl_s5100.c `start_normal_boot_bl1`, then `start_normal_boot_bootloader`): its first loader, done at G#3FFF, then its bootloader, done at G#FFFF. Both lie in BOOT, the first padded with zeros up to the second.
    // Where the second starts is read from the image, not written here: its header carries the word "head" (bytes `daeh`) 8 bytes in, and nothing else in BOOT does (komodo's g5400c-251201 radio: one, at G#B408, and Linux's log of that device names the two sizes G#B400 and G#16800, which is that split). Any other count is an image this driver does not know: it stops and says so.
    let split = if ferros_sys::komodo() {
        let marks: Vec<usize> = (0..img.len() / 4).map(|k| k * 4).filter(|&k| &img[k..k + 4] == b"daeh").collect();
        if marks.len() != 1 || marks[0] < 8 {
            return line(rep, alloc::format!("BOOT holds A#{} bootloader headers, not one: stopping\n", marks.len()));
        }
        marks[0] - 8
    } else {
        img.len()
    };
    let (one, two) = img.split_at(split);
    let n = rom_image(rep, "BOOT's first image", one);
    // init_control_messages, as captured: srinfo offset, capability offset, capability words, united status (DS detect G#4000).
    wr(IPC + 0x64, 0x40_0000);
    wr(IPC + 0x70, 0xA0);
    for off in [0xA0, 0xA4, 0xA8, 0xAC] {
        wr(IPC + off, 0);
    }
    // ap2cp_united_status: zeroed, then the dual-SIM detect field (bits [15:14], sbi_ds_det_pos 14) set to `ds_detect - 1` = 1, Linux's default of two SIMs (modem_ctrl_s5100.c get_ds_detect) — both captures show the pair, G#0 then G#4000 (an earlier reading of them missed the second write).
    wr(IPC + 0x808, 0);
    wr(IPC + 0x80C, 0);
    wr(IPC + 0x808, 1 << 14);
    // ap2cp_kerneltime (G#824): on a cold boot whatever the DRAM held (measured G#FF with flipped bits); zero. The handover block after it was assembled at boot (`read_board`); its cpsig comes from the disk now.
    wr(IPC + 0x824, 0);
    handover_cpsig(rep);
    if ferros_sys::komodo() {
        // The S5400's radio image carries the board table, so cbd's lookup finds a row there: revision and rf_config are that row's, taken from the kept choice (`rf_choice`). Without one the CP would boot with no RF configuration named: refused before the ROM is given anything.
        match rf_choice() {
            Ok(c) => {
                wr(HANDOVER + 0x08, c.hwinfo);
                wr(HANDOVER + 0x2C, c.rfid);
                line(rep, alloc::format!("handover block: revision A#{} and rf_config A#{} from the kept RF choice, its table's hash the partition's\n", c.hwinfo, c.rfid));
            }
            Err(e) => {
                wr(BOOT_STAGE, 0);
                return line(rep, alloc::format!("RF configuration: {e}: stopping before the ROM boot\n"));
            }
        }
    }
    // `init_legacy_link` (link_device_memory_legacy.c:228): magic and mem_access to 0, every ring's head and tail to 0, then the magic and mem_access = 1, both read back. On a cold boot the cursors are whatever the DRAM held (measured G#FFFF_FFFF), and the first frame has nowhere to go.
    wr(IPC, 0);
    wr(IPC + 0x4, 0);
    for off in [0x8, 0xC, 0x10, 0x14, 0x18, 0x1C, 0x20, 0x24] {
        wr(IPC + off, 0);
    }
    wr(IPC, 0xBDBD);
    wr(IPC + 0x4, 1);
    unsafe { core::arch::asm!("dsb sy") };
    line(rep, alloc::format!("magic G#{:X} mem_access G#{:X}; rings zeroed\n", rd(IPC), rd(IPC + 0x4)));
    wr(BOOT_STAGE, 0);
    let mut last = rom_send(rep, n, 0x3FFF);
    if last == 0x3FFF && !two.is_empty() {
        let n = rom_image(rep, "BOOT's second image", two);
        last = rom_send(rep, n, rom_done());
    }
    line(rep, alloc::format!("{}; msi status G#{:X}, cp2ap_msg G#{:X}, err_report G#{:X}\n", if last == rom_done() { "CP ROM DONE" } else { "boot_stage did not reach its end" }, rd(DBI + 0x830), rd(IPC + 0x804), rd(MSI_PAGE + 0x8)));
    cp2ap(rep, "cp2ap");
}

/// The radio image's board table (cbd reads it at every boot; here it is only hashed).
const HWCFG: &str = "/images/default/hardware_config.json";
/// The radio image's directory of RF_CFG files.
const RF_DIR: &str = "/images/default/";

/// komodo's RF configuration choice (ferros_kept rfcfg.rs; owner, 2026-12-26): the host read the radio image's board table once (tools/modem-rfcfg) and the vault keeps the row's file name, rfid and hwinfo with the table's BLAKE3 under `modem.rfcfg`.
/// The table on the partition is hashed here, never parsed; the choice is taken only when the hash is the kept one, so a radio image that changed is refused until the host reads its table again.
fn rf_choice() -> Result<ferros_kept::rfcfg::Choice, alloc::string::String> {
    let store = crate::store().ok_or_else(|| alloc::string::String::from("no `modem` store grant (spawn with `--store modem`)"))?;
    let mut doc = alloc::vec![0u8; 1 << 12];
    let n = ferros_sys::store_get(store, b"rfcfg", &mut doc).ok_or_else(|| alloc::string::String::from("no choice kept under `modem.rfcfg` (tools/modem-rfcfg makes it on the host)"))?;
    // WHY the test: the buffer holds 4 KiB and the document is some 200 bytes; a longer value is not one, and its tail was not copied.
    if n > doc.len() {
        return Err(alloc::format!("`modem.rfcfg` holds A#{n} bytes, not a choice document"));
    }
    let c = ferros_kept::rfcfg::parse(&doc[..n]).ok_or_else(|| alloc::string::String::from("`modem.rfcfg` is not a choice document"))?;
    let table = crate::partfs::read_f2fs(MODEM_PART, HWCFG)?;
    let hash = blake3::hash(&table);
    if *hash.as_bytes() != c.json {
        let h = hash.as_bytes();
        return Err(alloc::format!("the radio image's board table (A#{} bytes, BLAKE3 {:02x}{:02x}{:02x}{:02x}...) is not the one the kept choice was read from ({:02x}{:02x}{:02x}{:02x}...): the host reads the new table (tools/modem-rfcfg)", table.len(), h[0], h[1], h[2], h[3], c.json[0], c.json[1], c.json[2], c.json[3]));
    }
    Ok(c)
}

/// The chosen RF_CFG file's bytes as the CP takes them, `size` of them (the TOC's size for RF_CFG): the file as it is, or, where the radio image holds it gzipped (`.gz`, as komodo's does, and cbd opens either with zlib), its deflate stream opened and checked against the gzip trailer's CRC-32 and length.
fn rf_file(c: &ferros_kept::rfcfg::Choice, size: usize) -> Result<Vec<u8>, alloc::string::String> {
    let plain = alloc::format!("{RF_DIR}{}", c.file);
    let v = match crate::partfs::read_f2fs(MODEM_PART, &plain) {
        Ok(v) => v,
        Err(_) => gunzip(&crate::partfs::read_f2fs(MODEM_PART, &alloc::format!("{plain}.gz"))?, size).map_err(|e| alloc::format!("{plain}.gz: {e}"))?,
    };
    if v.len() != size {
        return Err(alloc::format!("{plain}: A#{} bytes, the TOC says A#{size}", v.len()));
    }
    Ok(v)
}

/// A gzip file's contents (RFC 1952: one member, deflate), at most `limit` bytes of them. A file from a partition: every field is checked, and anything else than a whole member with a good trailer is refused.
fn gunzip(z: &[u8], limit: usize) -> Result<Vec<u8>, &'static str> {
    // WHY the tests: the file is outside input; the header is 10 bytes, the trailer 8, and the optional fields are walked by their own lengths, each within the file.
    if z.len() < 18 || z[0] != 0x1F || z[1] != 0x8B || z[2] != 8 {
        return Err("not a gzip file");
    }
    let flags = z[3];
    let mut at = 10usize;
    let body_end = z.len() - 8;
    // FEXTRA: a two-byte length, then that many bytes.
    if flags & 4 != 0 {
        if at + 2 > body_end {
            return Err("gzip header cut short");
        }
        at += 2 + (z[at] as usize | (z[at + 1] as usize) << 8);
    }
    // FNAME, then FCOMMENT: each a NUL-ended string.
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            let Some(n) = z.get(at..body_end).and_then(|s| s.iter().position(|&b| b == 0)) else { return Err("gzip header cut short") };
            at += n + 1;
        }
    }
    // FHCRC: two bytes.
    if flags & 2 != 0 {
        at += 2;
    }
    if at > body_end {
        return Err("gzip header cut short");
    }
    let out = miniz_oxide::inflate::decompress_to_vec_with_limit(&z[at..body_end], limit).map_err(|_| "its deflate stream does not open within the TOC's size")?;
    let word = |k: usize| u32::from_le_bytes(z[body_end + k..body_end + k + 4].try_into().unwrap());
    if word(4) as usize != out.len() {
        return Err("its length is not the trailer's");
    }
    // CRC-32 (reflected G#EDB88320), a bit at a time: once a boot over 3 MiB.
    let mut crc = !0u32;
    for &b in &out {
        crc ^= b as u32;
        for _ in 0..8 {
            // The low bit spread to a mask, 0 or all ones: the negation is the algorithm, no overflow is guarded.
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    if !crc != word(0) {
        return Err("its CRC-32 is not the trailer's");
    }
    Ok(out)
}

/// What boot_stage reads when the CP's ROM has taken all it takes: every stage bit of the S5400's sixteen, of the S5300's fourteen (modem_ctrl.h `BOOT_STAGE_5400_DONE_MASK`, `BOOT_STAGE_5300_DONE_MASK`).
fn rom_done() -> u32 {
    if ferros_sys::komodo() { 0xFFFF } else { 0x3FFF }
}

/// An image into the ROM's image place, a word at a time; its length.
fn rom_image(rep: &mut Vec<u8>, what: &str, img: &[u8]) -> usize {
    for (i, w) in img.chunks(4).enumerate() {
        let mut b = [0u8; 4];
        b[..w.len()].copy_from_slice(w);
        wr(ROM_IMG + i * 4, u32::from_le_bytes(b));
    }
    line(rep, alloc::format!("{what}: G#{:X} bytes at G#{ROM_IMG:X}\n", img.len()));
    img.len()
}

/// The image's place and length told to the CP's ROM and its doorbell rung, then up to four seconds for boot_stage to read `want`; the stage as last read.
fn rom_send(rep: &mut Vec<u8>, n: usize, want: u32) -> u32 {
    wr(MSI_PAGE + 0x14, ROM_IMG as u32);
    wr(MSI_PAGE + 0x18, 0);
    wr(MSI_PAGE + 0x1C, n as u32);
    unsafe { core::arch::asm!("dsb sy") };
    ring_doorbell(0x1_0000);
    let t0 = now();
    let mut last = 0xFFFF_FFFFu32;
    let mut trace = alloc::string::String::from("boot_stage:");
    while since_us(t0) < 4_000_000 {
        let s = rd(BOOT_STAGE);
        if s != last {
            trace.push_str(&alloc::format!(" G#{s:X}@A#{}ms", since_us(t0) / 1000));
            last = s;
        }
        if s == want {
            break;
        }
        us(1000);
    }
    trace.push('\n');
    line(rep, trace);
    last
}

/// `diag modem sN`: stages 0..=N.
pub fn stages(rep: &mut Vec<u8>, n: u8) {
    if !survey(rep) || n < 1 {
        return;
    }
    UP_T0.store(now(), core::sync::atomic::Ordering::Relaxed);
    // From the CP and the link taken down, as `up_phases`.
    off(rep);
    power_on(rep, n == 1);
    if n < 2 {
        return;
    }
    ms(200);
    phy(rep);
    if n < 3 || !link(rep) || n < 4 || !endpoint(rep) || n < 5 {
        return;
    }
    rom_boot(rep);
    if n < 6 {
        return;
    }
    let stage = rd(BOOT_STAGE);
    if stage != rom_done() {
        return line(rep, alloc::format!("boot_stage G#{stage:X} before the link cycle, not the ROM's G#{:X}: stopping\n", rom_done()));
    }
    if !link_cycle(rep) || n < 7 {
        return;
    }
    let mut seq = None;
    download(rep, &mut seq);
    match (n, seq) {
        (8, Some(s)) => start_and_watch(rep, s),
        (9, Some(s)) => {
            start_and_handshake(rep, s, false, 0);
        }
        // Stage 10 (G#A) watches with probe 0, each stage after it with one more, up to G#12 (probe 8); there is no stage after G#12.
        (10..=18, Some(s)) => {
            let probe = n - 10;
            if start_and_handshake(rep, s, true, probe) {
                watch_online(rep, now(), probe);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Stages 6-7: the link cycle the CP's jump to its downloaded bootloader forces, then the boot-channel download (MODEM-BOOT-RECON.md "Boot channel G#F1").

/// RAW ring cursors in the IPC region: the AP writes at the tx head and reads at the rx tail.
const TXQ_HEAD: usize = IPC + 0x18;
const TXQ_TAIL: usize = IPC + 0x1C;
const RXQ_HEAD: usize = IPC + 0x20;
const RXQ_TAIL: usize = IPC + 0x24;
/// The TX ring is the one part of the windows mapped Normal non-cacheable (kernel cachemap.rs `MODEM_TX_NC`): what goes into it must be ordered before the head's write by a `dsb sy` (`publish`, `ring_frame`, and the ROM image before its doorbell in `rom_boot`).
const TX_RING: usize = IPC + 0x3000;
const TX_RING_LEN: u32 = 0x1F_D000;
const RX_RING: usize = IPC + 0x20_0000;
const RX_RING_LEN: u32 = 0x20_0000;
/// The FMT ring pair, the other half of the legacy link: the CP answers our boot-channel frames on RAW but announces itself on FMT (its `cp2ap_msg` reads G#83 = INT_VALID | SEND_FMT | SEND_RAW).
const FMT_RXQ_HEAD: usize = IPC + 0x10;
const FMT_RXQ_TAIL: usize = IPC + 0x14;
const FMT_RX_RING: usize = IPC + 0x2000;
const FMT_RX_RING_LEN: u32 = 0x1000;
const AP2CP_MSG: usize = IPC + 0x800;
/// `mask2int(MASK_SEND_DATA)` (link_device_memory.h): data waiting in a ring.
const INT_SEND_DATA: u32 = 0x0081;
/// Doorbell values: `int_ap2cp_* | G#1_0000` — message 0, PCIe link ack G#E.
const DB_MSG: u32 = 0x1_0000;
const DB_LINK_ACK: u32 = 0x1_000E;
/// The boot channel.
const CH_BOOT: u8 = 0xF1;
/// Largest data bytes in one frame, as the capture shows the daemon using.
const CHUNK: usize = 0xC000;

fn wr8(a: usize, v: u8) {
    crate::hw::win_wr8(a, v)
}
fn rd8(a: usize) -> u8 {
    crate::hw::win_rd8(a)
}

/// The ch0 PHY power-down (`exynos_pcie_rc_phy_all_pwrdn`, ch0 branch): what the RC does before PERST drops, so the PHY comes back cleanly on the next `phy()`.
fn phy_pwrdn() {
    clr(PHY + 0x204, 3 << 2);
    wr(PCS + 0x150, 0x3_00D9);
    us(5);
    for (off, v) in [(0x1044, 0x2A), (0x1048, 0xAA), (0x104C, 0xA8), (0x1050, 0x80), (0x185C, 0x0A)] {
        wr(PHY + off, v);
    }
    us(1);
    for (off, v) in [(0x2044, 0x2A), (0x2048, 0xAA), (0x204C, 0xA8), (0x2050, 0x80), (0x285C, 0x0A)] {
        wr(PHY + off, v);
    }
    us(1);
    wr(PHY + 0x208, 0xFF);
    wr(PHY + 0x228, 0xFF);
    us(1);
    wr(PHY + 0x580, 0x0A);
    wr(PHY + 0x928, 0xAA);
    wr(PHY + 0x00C, 0x0A);
    let v = rd(PHY + 0x600);
    wr(PHY + 0x600, v | 2 << 4);
    wr(PCS + 0x150, 0x3_00DE);
    us(5);
    for _ in 0..100 {
        if rd(PHY + 0x260) & 4 == 0 {
            break;
        }
        us(1);
    }
    set(UDBG + 0xC700, 1 << 1);
    us(10);
}

/// Drop the link the way `exynos_pcie_rc_poweroff` does (pcie-exynos-rc.c 4005-4050), which is more than PERST and the LTSSM: the PHY input clock goes back to the oscillator first, and a SOFT_PWR_RESET pulse (ELBI G#3A4 bit 1, 20 us low) runs before the PHY powers down. Without those two the CP's endpoint never retrains (2026-10-20).
fn link_down() {
    pme_turn_off();
    PERST.out(false);
    clr(SOC + 0x4000, 0x3);
    wr(ELBI + 0x054, 0);
    let v = rd(ELBI + 0x3A4);
    wr(ELBI + 0x3A4, v & !2);
    us(20);
    wr(ELBI + 0x3A4, v | 2);
    phy_pwrdn();
}

/// Link drops that sent PME_Turn_Off, those the CP acknowledged, and those that reached L2 (`pme_turn_off`), for the service's line at a CP's crash.
pub static PME_SENT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
pub static PME_ACKED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
pub static PME_L2: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The link told it is going down, before PERST (`exynos_pcie_rc_send_pme_turn_off`, the first step of `exynos_pcie_rc_poweroff` on a link that is up): the exit from L1 asked (ELBI G#6C, and G#3BC's mode bit 0 cleared with bit 4 set), PME_Turn_Off sent (G#118), the endpoint's acknowledgement awaited (IRQ0 bit 29), the message taken back, then the link's L2 awaited (LTSSM G#15).
/// Each wait is Linux's: 2000 looks 10 us apart, 20 ms; a CP that answers neither is dropped all the same, as there.
/// Without it komodo's S5400, online, lost PHONE_ACTIVE after the first idle suspend (2026-12-26: the link dropped under it with no word); the S5300 took the bare drop.
fn pme_turn_off() {
    use core::sync::atomic::Ordering::Relaxed;
    // komodo alone for now: husky's and akita's S5300 run with the bare drop, and this step has not been run on either (the Pro was not on the cable, 2026-12-26). Linux sends it on every board; to be tried there and this line removed.
    if !ferros_sys::komodo() {
        return;
    }
    // WHY the test: Linux sends the message only on a link that is up (LTSSM from recovery G#D to L1 idle G#14); on a link already down there is no one to tell.
    if !(0xD..=0x14).contains(&(rd(ELBI + 0x2C8) & 0x3F)) {
        return;
    }
    PME_SENT.fetch_add(1, Relaxed);
    wr(ELBI + 0x06C, 1);
    wr(ELBI + 0x3BC, rd(ELBI + 0x3BC) & !1 | 1 << 4);
    wr(ELBI + 0x118, 1);
    let t = now();
    while since_us(t) < 20_000 {
        if rd(ELBI) & 1 << 29 != 0 {
            PME_ACKED.fetch_add(1, Relaxed);
            us(10);
            break;
        }
    }
    wr(ELBI + 0x118, 0);
    let t = now();
    while since_us(t) < 20_000 {
        if rd(ELBI + 0x2C8) & 0x3F == 0x15 {
            PME_L2.fetch_add(1, Relaxed);
            break;
        }
    }
}

/// The PHY and the link, up to `tries` attempts: Gen3 x2 as the driver asks for after the ROM stage, then Gen1 x1, alternating. Each attempt is a full PHY configuration with the link dropped in between, and a run that fails them all leaves the PHY up so the next ELBI read does not stall the core.
fn link_tries(rep: &mut Vec<u8>, tries: u32) -> bool {
    for attempt in 1..=tries {
        let (speed, lanes) = if attempt % 2 == 1 { (3, 2) } else { (1, 1) };
        phy(rep);
        if link_at(rep, speed, lanes) {
            line(rep, alloc::format!("link up on attempt A#{attempt} (Gen{speed} x{lanes}); status G#{:X}\n", rd(DBI + 0x80)));
            return true;
        }
        link_down();
        ms(10);
    }
    phy(rep);
    PERST.out(true);
    line(rep, alloc::format!("no link in A#{tries} attempts; PHY left up so the registers stay readable\n"));
    false
}

/// Stage 6: the link between the ROM stage and the download (`start_normal_boot` steps f-h).
///
/// `s5100_poweroff_pcie` waits 30 ms and then refuses to drop the link if CP2AP_WAKEUP already reads 1 or a transmit is pending (`modem_ctrl_s5100.c:1661-1675`); otherwise it drops it, step (g) waits for the CP to raise CP2AP_WAKEUP (20 ms x 200), and step (h) brings it back at Gen3 x2 and rings the link acknowledgement.
fn link_cycle(rep: &mut Vec<u8>) -> bool {
    ms(30);
    if CP2AP_WAKEUP.get() {
        line(rep, alloc::format!("cycle: CP2AP_WAKEUP already high, link kept\n"));
    } else {
        link_down();
        line(rep, alloc::format!("cycle: link dropped, waiting for the CP\n"));
        let t0 = now();
        let mut up = false;
        while since_us(t0) < 4_000_000 {
            
            if CP2AP_WAKEUP.get() {
                up = true;
                break;
            }
            ms(20);
        }
        line(rep, alloc::format!("cycle: CP2AP_WAKEUP {} after A#{} ms\n", if up { "high" } else { "still low" }, since_us(t0) / 1000));
        if !up {
            return false;
        }
        AP2CP_WAKEUP.out(true);
        ms(5);
        if !link_tries(rep, 6) || !endpoint(rep) {
            return false;
        }
    }
    ring_doorbell(DB_LINK_ACK);
    line(rep, alloc::format!("link ack rung (G#{DB_LINK_ACK:X})\n"));
    true
}

/// One boot-channel frame, assembled in ordinary memory as the 8-byte words it goes into the ring as: the 12-byte SIT header, the command word, `body`, the data, then zeros to a multiple of 8 bytes (every frame takes a multiple of 8 bytes in the ring: cpif `exynos_calc_padding_size`, the capture's G#A321 is G#14 long and moves the head G#18).
/// Every boot-channel frame's header, command and body come to 24 bytes or fewer, and a data frame's to exactly 24, so a data frame's data starts on a word and is read from the partition straight into its place here.
struct Frame {
    w: Vec<u64>,
    /// The frame's length in bytes, the zeros after it not counted (the header's length field).
    len: usize,
}

impl Frame {
    /// Room for a frame with up to `data_max` bytes of data after a body of up to 10 bytes.
    fn new(data_max: usize) -> Self {
        Frame { w: alloc::vec![0; (24 + data_max + 7) >> 3], len: 0 }
    }
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the words' own memory seen as bytes: u8 needs no alignment and every bit pattern is a u8.
        unsafe { core::slice::from_raw_parts_mut(self.w.as_mut_ptr() as *mut u8, self.w.len() << 3) }
    }
    /// The header (frame counter `seq`), the command and `body`, for a frame whose data after them is `data_len` bytes, and the zeros after it; the data's own place is `data`.
    fn begin(&mut self, seq: u16, cmd: u16, body: &[u8], data_len: usize) {
        let total = 14 + body.len() + data_len;
        // The frame counter is a full u16 in bytes 2–3 (the capture runs past G#FF); the channel's own sequence is its low byte.
        let hdr = [0xCD, 0xAB, seq as u8, (seq >> 8) as u8, 0x00, 0xC0, total as u8, (total >> 8) as u8, CH_BOOT, seq as u8, 0, 0];
        let b = self.bytes();
        b[..12].copy_from_slice(&hdr);
        b[12..14].copy_from_slice(&cmd.to_le_bytes());
        b[14..14 + body.len()].copy_from_slice(body);
        b[total..(total + 7) & !7].fill(0);
        self.len = total;
    }
    /// The place of the data after a body of `body_len` bytes.
    fn data(&mut self, body_len: usize, n: usize) -> &mut [u8] {
        &mut self.bytes()[14 + body_len..14 + body_len + n]
    }
}

/// Copy frame `f` into the TX ring at `pos`, a word a store, wrapping at the ring's end; the position after it. Nothing is published: the CP reads only up to the head (`publish`), so a frame can be written past the head while the CP still takes the one before it.
fn ring_put(pos: u32, f: &Frame) -> Result<u32, alloc::string::String> {
    let padded = (f.len + 7) & !7;
    let tail = rd(TXQ_TAIL);
    // WHY: the tail is the CP's word in shared memory and the free space is computed from it; a cursor outside the ring, or a position off a word boundary (every frame is a multiple of 8 bytes from 0, so it is never off one unless something else wrote the cursor), would put the frame where the CP does not read it.
    if pos >= TX_RING_LEN || tail >= TX_RING_LEN || pos & 7 != 0 {
        return Err(alloc::format!("tx ring bad: head {pos} tail {tail}"));
    }
    let free = (tail + TX_RING_LEN - pos - 1) % TX_RING_LEN;
    if (free as usize) < padded {
        return Err(alloc::format!("tx ring full: head {pos} tail {tail} need {padded}"));
    }
    let words = &f.w[..padded >> 3];
    // The words up to the ring's end, then the rest from its start (none when the frame does not reach the end): the split point, not a limit. The ring's length is a multiple of 8, so a frame wraps between two words.
    let first = (((TX_RING_LEN - pos) >> 3) as usize).min(words.len());
    crate::hw::win_write_words(TX_RING + pos as usize, &words[..first]);
    crate::hw::win_write_words(TX_RING, &words[first..]);
    Ok((pos + padded as u32) % TX_RING_LEN)
}

/// The head moved to `pos`: everything `ring_put` wrote before it is the CP's to take.
fn publish(pos: u32) {
    unsafe { core::arch::asm!("dsb sy") };
    wr(TXQ_HEAD, pos);
    unsafe { core::arch::asm!("dsb sy") };
    // No mask and no doorbell: on the boot channel the CP polls the ring. In the whole Android capture the AP writes `ap2cp_msg` exactly once (zero, at `init_legacy_link`) and never again, and rings no doorbell per frame. Writing G#81 and ringing per frame got the first frame answered and every later one consumed in silence (2026-10-20).
}

/// One boot-channel frame with no data (a command, or MAIN's CRC), written and published.
fn send_frame(seq: &mut u16, cmd: u16, body: &[u8]) -> Result<(), alloc::string::String> {
    *seq = seq.wrapping_add(1);
    let mut f = Frame::new(0);
    f.begin(*seq, cmd, body, 0);
    publish(ring_put(rd(TXQ_HEAD), &f)?);
    Ok(())
}

/// Between looks at the RX rings while a boot-channel answer is due, in µs.
/// The CP signals each answer by MSI (Android takes it in its NAPI poll, link_device.c `bootdump_rx_work`), which this driver does not take yet (no interrupt grant; the PCIe ch0 MSI lines are SPI 416-420, zuma.h, `separated-msi`), so it looks: a look is two reads of the IPC page, and at 4 µs an answer is seen within 4 µs of its coming. At the 200 µs this was, each of MAIN's 1998 frames lost 100 µs on average.
const ACK_SPIN_US: u64 = 1 << 2;

/// Wait for a frame on the boot channel and return its command word. Frames are consumed from the RX ring whatever they are.
fn recv_frame(ms_wait: u64) -> Result<u16, alloc::string::String> {
    let t0 = now();
    loop {
        for (name, base, len_max, headr, tailr) in [("raw", RX_RING, RX_RING_LEN, RXQ_HEAD, RXQ_TAIL), ("fmt", FMT_RX_RING, FMT_RX_RING_LEN, FMT_RXQ_HEAD, FMT_RXQ_TAIL)] {
            let head = rd(headr);
            let mut tail = rd(tailr);
            if head >= len_max || tail >= len_max {
                return Err(alloc::format!("{name} rx ring bad: head {head} tail {tail}"));
            }
            if head == tail {
                continue;
            }
            let at = |o: u32| rd8(base + ((tail + o) % len_max) as usize);
            if at(0) != 0xCD || at(1) != 0xAB {
                return Err(alloc::format!("no frame header at {name} rx tail {tail}: G#{:02X}{:02X}", at(1), at(0)));
            }
            let flen = at(6) as u32 | (at(7) as u32) << 8;
            let cmd = at(12) as u16 | (at(13) as u16) << 8;
            tail = (tail + ((flen.max(12) + 7) & !7)) % len_max;
            wr(tailr, tail);
            // No line per frame and no MSI-status clear here (a register write is a syscall, and 2000 console lines a boot): the section's line says what its frames cost, and the MSI status is cleared by the handshake and every service pass after.
            return Ok(cmd);
        }
        if since_us(t0) > ms_wait * 1000 {
            return Err(alloc::format!("no reply in A#{ms_wait} ms (tx head {} tail {}, raw rx head {} tail {}, fmt rx head {} tail {}, cp2ap_msg G#{:X})", rd(TXQ_HEAD), rd(TXQ_TAIL), rd(RXQ_HEAD), rd(RXQ_TAIL), rd(FMT_RXQ_HEAD), rd(FMT_RXQ_TAIL), rd(IPC + 0x804)));
        }
        us(ACK_SPIN_US);
    }
}

/// One command and its answer: the CP answers G#Axxx with the same number in G#Cxxx.
fn command(seq: &mut u16, cmd: u16, body: &[u8], ms_wait: u64) -> Result<(), alloc::string::String> {
    send_frame(seq, cmd, body)?;
    let got = recv_frame(ms_wait)?;
    let want = (cmd & 0x0FFF) | 0xC000;
    if got != want {
        return Err(alloc::format!("sent G#{cmd:04X}, expected G#{want:04X}, got G#{got:04X}"));
    }
    Ok(())
}

/// Where a section's time went, in timer ticks: getting its bytes (for MAIN, VSS and APM out of the reader's buffers, `Feed`: the copy and any wait for the reader), writing its frames into the ring, and waiting for the CP's answers. The first two run while the CP takes the frame before (`send_data`), so the wait is what is left of the CP's turn after them: a section whose wait is near zero is the AP's to speed up, one whose wait is most of it is the CP's.
#[derive(Default)]
struct Spent {
    read: u64,
    copy: u64,
    wait: u64,
}

/// Send one section over the boot channel: begin (G#A1n0), the data frames (G#A1nB, each acked), end (G#A1nD), and one line of where its time went. `read` fills the data at an offset.
fn send_section<F: FnMut(u64, &mut [u8]) -> Result<(), alloc::string::String>>(rep: &mut Vec<u8>, seq: &mut u16, id: u32, size: u32, mut read: F) -> Result<(), alloc::string::String> {
    let n = ((id & 0xF) << 4) as u16;
    let t0 = now();
    let mut s = Spent::default();
    command(seq, 0xA100 | n, &[0, 0], 2000)?;
    let frames = send_data(seq, id, size, &mut read, &mut s)?;
    command(seq, 0xA10D | n, &[0, 0], 2000)?;
    // Never 0 µs: two of the CP's answers lie inside it.
    let us_all = since_us(t0);
    let ms = |t: u64| t * 1000 / crate::hw::freq();
    line(rep, alloc::format!("section A#{id}: G#{size:X} bytes in A#{frames} frames, A#{} ms (reading A#{} ms, into the ring A#{} ms, waiting for the CP A#{} ms), A#{} MB/s\n", us_all / 1000, ms(s.read), ms(s.copy), ms(s.wait), size as u64 / us_all));
    Ok(())
}

/// A section's data frames (G#A1nB {u16 chunk + 8, u32 total, u32 offset, data}), each acked by G#C1nB; how many.
/// Stop and wait, as cbd runs it (`std_udl_req_resp`: one frame out, then its answer), but the AP's own work for a frame runs while the CP takes the one before: frame k+1 is filled (from the reader's buffers or memory) and written into the ring past the head right after frame k is published, and is published the moment k's answer comes. A frame then costs the longer of the CP's turn and the AP's, not their sum.
fn send_data<F: FnMut(u64, &mut [u8]) -> Result<(), alloc::string::String>>(seq: &mut u16, id: u32, size: u32, read: &mut F, s: &mut Spent) -> Result<u32, alloc::string::String> {
    let ack = 0xC10B | ((id & 0xF) << 4) as u16;
    if size == 0 {
        return Ok(0);
    }
    let mut f = Frame::new(CHUNK);
    let mut next = stage_data(&mut f, seq, id, size, 0, rd(TXQ_HEAD), read, s)?;
    let mut off = 0u32;
    let mut frames = 0u32;
    loop {
        let (end, want) = next;
        publish(end);
        let at = off;
        off += want;
        frames += 1;
        // The next frame, beside the CP's turn with this one.
        let staged = if off < size { Some(stage_data(&mut f, seq, id, size, off, end, read, s)?) } else { None };
        let t = now();
        let got = recv_frame(4000)?;
        s.wait += now() - t;
        if got != ack {
            return Err(alloc::format!("section A#{id} at G#{at:X}: expected G#{ack:04X}, got G#{got:04X}"));
        }
        match staged {
            Some(x) => next = x,
            None => return Ok(frames),
        }
    }
}

/// The section's next data frame (counter `seq` + 1) from byte `off`: its data filled by `read` straight into its place in `f`, then the frame written into the ring at `pos`, not published. The ring position after it and the data bytes it carries.
fn stage_data<F: FnMut(u64, &mut [u8]) -> Result<(), alloc::string::String>>(f: &mut Frame, seq: &mut u16, id: u32, size: u32, off: u32, pos: u32, read: &mut F, s: &mut Spent) -> Result<(u32, u32), alloc::string::String> {
    let want = (size - off).min(CHUNK as u32);
    let mut body = [0u8; 10];
    body[..2].copy_from_slice(&((want + 8) as u16).to_le_bytes());
    body[2..6].copy_from_slice(&size.to_le_bytes());
    body[6..].copy_from_slice(&off.to_le_bytes());
    *seq = seq.wrapping_add(1);
    f.begin(*seq, 0xA10B | ((id & 0xF) << 4) as u16, &body, want as usize);
    let t = now();
    read(off as u64, f.data(body.len(), want as usize))?;
    let t1 = now();
    let end = ring_put(pos, f)?;
    s.read += t1 - t;
    s.copy += now() - t1;
    Ok((end, want))
}

/// The firmware's bytes read beside the boot channel (2026-11-12: the read was 1161 ms of MAIN's 3683 on the Pro, one 48 KiB partition read a frame on the frame loop's own time). A reader thread reads `modem.bin` from MAIN's start to APM's end in calls of `FEED_CHUNK`, each one UFS run (the kernel's largest: kernel partfs.rs `PART_CHUNK_RUNS`, ferros_hal `RUN_MAX`, 256 blocks), into `FEED_BUFS` buffers in turn; the frame loop copies each frame's bytes out of them and waits only when it catches the reader up.
/// MAIN, VSS and APM lie back to back in the file in the order they are sent (the TOC: G#1_6C10, G#5DB_7810, G#623_441C), so the reader runs on across the section boundaries and MAIN's CRC exchange, and starts during the download's opening pause.
const FEED_CHUNK: usize = 1 << 20;
const FEED_BUFS: u64 = 1 << 2;
/// Chunks read (the reader's count), `u64::MAX` once a read failed.
static FEED_FILLED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Chunks the frame loop is done with: their buffers are the reader's again.
static FEED_FREED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// 1 while the reader waits for a buffer: only then does the frame loop's release wake it (a wake is a syscall, and a syscall waits on the kernel lock while a partition read holds it).
static FEED_WAITING: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// 1: the frame loop is done (or gave up) and the reader is to leave.
static FEED_STOP: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// 1 from the reader's start until it has left.
static FEED_RUNNING: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The reader's time inside its partition reads (timer ticks) and their count.
static FEED_TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static FEED_CALLS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// The reader's job: the partition, the file, the range of the file (from a 4 KiB boundary) and the buffers' address. Written before the reader is spawned, read by it once, not written again until it has left.
static mut FEED_JOB: Option<(crate::partfs::Mount, crate::partfs::Inode, u64, u64, usize)> = None;
static mut FEED_STACK: [u8; 1 << 16] = [0; 1 << 16];

/// The frame loop's side of the reader: the buffers it owns, the range's start, and the chunk it has reached (every chunk below it released).
struct Feed {
    _bufs: Vec<u8>,
    at: *mut u8,
    from: u64,
    reached: u64,
}

impl Feed {
    /// The reader started on bytes `lo..hi` of `ino`.
    fn start(m: &crate::partfs::Mount, ino: &crate::partfs::Inode, lo: u64, hi: u64) -> Result<Feed, alloc::string::String> {
        use core::sync::atomic::Ordering::SeqCst;
        let from = lo & !0xFFF;
        let mut bufs = alloc::vec![0u8; FEED_CHUNK * FEED_BUFS as usize];
        let at = bufs.as_mut_ptr();
        unsafe { *(&raw mut FEED_JOB) = Some((m.clone(), ino.clone(), from, hi, at as usize)) };
        for w in [&FEED_FILLED, &FEED_FREED, &FEED_WAITING, &FEED_STOP, &FEED_TICKS, &FEED_CALLS] {
            w.store(0, SeqCst);
        }
        FEED_RUNNING.store(1, SeqCst);
        if ferros_sys::thread_spawn(feed_reader, unsafe { &mut *(&raw mut FEED_STACK) }, 0) == ferros_sys::ERR {
            FEED_RUNNING.store(0, SeqCst);
            return Err(alloc::format!("the firmware's reader thread did not start"));
        }
        Ok(Feed { _bufs: bufs, at, from, reached: 0 })
    }

    /// `out.len()` bytes of the file from `pos`. Calls go forward thru the file (the sections in file order), never back below the chunk the last one reached.
    fn read(&mut self, pos: u64, out: &mut [u8]) -> Result<(), alloc::string::String> {
        use core::sync::atomic::Ordering::{Acquire, SeqCst};
        let mut done = 0;
        while done < out.len() {
            let p = pos + done as u64 - self.from;
            let c = p / FEED_CHUNK as u64;
            // WHY: a released chunk's buffer is the reader's again; a read below it is a section out of file order, which the TOC this was written for does not have. Fail loud rather than send the CP bytes that are not there.
            if c < self.reached {
                return Err(alloc::format!("{MODEM_BIN}: G#{:X} is behind the reader (chunk A#{c}, released below A#{})", pos + done as u64, self.reached));
            }
            if c > self.reached {
                self.reached = c;
                FEED_FREED.store(c, SeqCst);
                if FEED_WAITING.load(SeqCst) != 0 {
                    ferros_sys::wake(&FEED_FREED, 1);
                }
            }
            loop {
                let f = FEED_FILLED.load(Acquire);
                if f == u64::MAX {
                    return Err(alloc::format!("{MODEM_BIN}: the reader's partition read failed"));
                }
                if f > c {
                    break;
                }
                ferros_sys::wait(&FEED_FILLED, f, 0);
            }
            let o = (p % FEED_CHUNK as u64) as usize;
            // The piece of this read in chunk c: where the chunk ends or the read does (the split point, not a limit).
            let n = (FEED_CHUNK - o).min(out.len() - done);
            // SAFETY: chunk c is filled (FEED_FILLED > c, acquired) and not released, so the reader writes only the other buffers; `o + n` stays inside this chunk's buffer.
            unsafe { core::ptr::copy_nonoverlapping(self.at.add((c % FEED_BUFS) as usize * FEED_CHUNK + o), out[done..].as_mut_ptr(), n) };
            done += n;
        }
        Ok(())
    }
}

impl Drop for Feed {
    /// The reader stopped and gone before the buffers go: the word it may sleep on is moved, so its wait returns.
    fn drop(&mut self) {
        use core::sync::atomic::Ordering::{Acquire, SeqCst};
        FEED_STOP.store(1, SeqCst);
        FEED_FREED.store(u64::MAX >> 1, SeqCst);
        ferros_sys::wake(&FEED_FREED, 1);
        loop {
            let r = FEED_RUNNING.load(Acquire);
            if r == 0 {
                break;
            }
            ferros_sys::wait(&FEED_RUNNING, r, 0);
        }
    }
}

/// The reader thread (`Feed`): each chunk into the next buffer once the frame loop has released the chunk a lap behind it, then said filled.
extern "C" fn feed_reader(_: u64) -> ! {
    use core::sync::atomic::Ordering::{Relaxed, Release, SeqCst};
    // SAFETY: written by `Feed::start` before this thread was spawned; not written again until FEED_RUNNING says this thread has left.
    let (mut m, ino, from, to, bufs) = unsafe { (*(&raw const FEED_JOB)).clone().unwrap() };
    let mut c = 0u64;
    while from + c * (FEED_CHUNK as u64) < to {
        FEED_WAITING.store(1, SeqCst);
        loop {
            let fr = FEED_FREED.load(SeqCst);
            if c < fr + FEED_BUFS {
                break;
            }
            ferros_sys::wait(&FEED_FREED, fr, 0);
        }
        FEED_WAITING.store(0, SeqCst);
        if FEED_STOP.load(SeqCst) != 0 {
            break;
        }
        let at = from + c * FEED_CHUNK as u64;
        // The last chunk ends with APM: its length, not a limit.
        let n = (to - at).min(FEED_CHUNK as u64) as usize;
        // SAFETY: chunk c's buffer, which the frame loop has released (FEED_FREED + FEED_BUFS > c) and reads again only once FEED_FILLED passes c.
        let out = unsafe { core::slice::from_raw_parts_mut((bufs + (c % FEED_BUFS) as usize * FEED_CHUNK) as *mut u8, n) };
        let t = now();
        let ok = matches!(m.read(&ino, at, out), Ok(k) if k == n);
        FEED_TICKS.fetch_add(now() - t, Relaxed);
        FEED_CALLS.fetch_add(1, Relaxed);
        if !ok {
            FEED_FILLED.store(u64::MAX, Release);
            ferros_sys::wake(&FEED_FILLED, 1);
            break;
        }
        c += 1;
        FEED_FILLED.store(c, Release);
        ferros_sys::wake(&FEED_FILLED, 1);
    }
    FEED_RUNNING.store(0, Release);
    ferros_sys::wake(&FEED_RUNNING, 1);
    ferros_sys::thread_exit(0)
}

/// Stage 7: the boot-channel download. MAIN, VSS and APM come out of `modem.bin`, the three NV sections out of the per-unit files on f2fs (efs, modem_userdata); START is not sent.
fn download(rep: &mut Vec<u8>, seq_out: &mut Option<u16>) {
    let mut m = match crate::partfs::mount(MODEM_PART) {
        Ok(m) => m,
        Err(e) => return line(rep, alloc::format!("{e}\n")),
    };
    let ino = match m.open(MODEM_BIN) {
        Ok(i) => i,
        Err(e) => return line(rep, alloc::format!("{e}\n")),
    };
    let mut first = alloc::vec![0u8; 4096];
    if let Err(e) = m.read(&ino, 0, &mut first) {
        return line(rep, alloc::format!("{e}\n"));
    }
    let toc = toc(&first);
    // The per-unit NV files, read before anything is sent so a missing file stops the download before it starts (cbd would stand in all-G#FF; ferros does not).
    let mut nv = Vec::new();
    for (part, path, id) in [("efs", "/nv_normal.bin", 5u32), ("efs", "/nv_protected.bin", 6), ("modem_userdata", "/replay_region.bin", 7)] {
        match crate::partfs::read_f2fs(part, path) {
            Ok(v) if v.len() == 0x8_0000 => nv.push((path, id, v)),
            Ok(v) => return line(rep, alloc::format!("{part}{path}: A#{} bytes, expected G#8_0000\n", v.len())),
            Err(e) => return line(rep, alloc::format!("{e}\n")),
        }
    }
    // komodo: the sections after the image's own: the RF configuration (the kept choice's file, `rf_file`), then the NV, each under its place in the TOC, which is cbd's stage number for it (cbd.c's stage table is filled by the entry's position; its log of this device: "stage=10, name:REPLAY"). For REPLAY the TOC's own number is NV_PROT's (9 twice; cbd: "REPLAY index(9) is the same as NV_PROT, add stage count"), and under the number after the TOC's largest (A#11) the CP took the start and the data and never answered the end (2026-12-26).
    let mut after: Vec<(&str, u32, Vec<u8>)> = Vec::new();
    if ferros_sys::komodo() {
        let place = |name: &str| toc.iter().position(|s| s.name() == name).map(|k| (k as u32, toc[k].size));
        let (Some((rf_at, rf_size)), Some((norm, _)), Some((prot, _)), Some((replay, _))) = (place("RF_CFG"), place("NV_NORM"), place("NV_PROT"), place("REPLAY")) else {
            return line(rep, alloc::format!("the TOC lacks one of RF_CFG, NV_NORM, NV_PROT, REPLAY\n"));
        };
        let rf = match rf_choice().and_then(|c| rf_file(&c, rf_size as usize)) {
            Ok(v) => v,
            Err(e) => return line(rep, alloc::format!("RF configuration: {e}: stopping before the download\n")),
        };
        line(rep, alloc::format!("RF_CFG: the kept choice's file, G#{:X} bytes, section A#{rf_at}\n", rf.len()));
        after.push(("RF_CFG", rf_at, rf));
        let mut files = nv.drain(..);
        for (name, n) in [("NV_NORM", norm), ("NV_PROT", prot), ("REPLAY", replay)] {
            after.push((name, n, files.next().unwrap().2));
        }
    }
    // MAIN, VSS and APM from the TOC, and the reader started on their bytes (`Feed`): it reads ahead thru the opening pause.
    let mut secs = Vec::new();
    if ferros_sys::komodo() {
        // The S5400's bootloader takes the image's sections in the TOC's own order, each under its TOC number (cbd's `load_cp_image_by_stage`; komodo's TOC: PSP 2, MAIN 3, APM 4, VSS 5, DBGCORE 6): every entry after BOOT that lies in modem.bin (an offset), but INFO, which the CP sends and no one loads. MAIN alone sent after the TOC went unanswered (2026-12-26).
        for s in toc.iter().filter(|s| s.offset != 0 && !matches!(s.name(), "BOOT" | "INFO")) {
            secs.push((s.name(), s));
        }
        if secs.is_empty() {
            return line(rep, alloc::format!("no section to load in the TOC\n"));
        }
    } else {
        for name in ["MAIN", "VSS", "APM"] {
            match toc.iter().find(|s| s.name() == name) {
                Some(s) => secs.push((name, s)),
                None => return line(rep, alloc::format!("{name}: not in the TOC\n")),
            }
        }
    }
    let lo = secs.iter().map(|(_, s)| s.offset as u64).min().unwrap();
    let hi = secs.iter().map(|(_, s)| s.offset as u64 + s.size as u64).max().unwrap();
    let mut feed = match Feed::start(&m, &ino, lo, hi) {
        Ok(f) => f,
        Err(e) => return line(rep, alloc::format!("{e}\n")),
    };
    // The daemon's first boot-channel write comes well after the link acknowledgement; give the CP's bootloader the same breathing room.
    ms(500);
    let t_dl = now();
    let mut seq = 0u16;
    let mut step = |rep: &mut Vec<u8>, what: &str, r: Result<(), alloc::string::String>| -> bool {
        match r {
            Ok(()) => true,
            Err(e) => {
                line(rep, alloc::format!("{what}: {e}\n"));
                false
            }
        }
    };
    // Stage 1 is the TOC itself (cbd `build_std_dload_control`, decoded 2026-10-24): start G#A110 → G#C110, one data frame G#A11B carrying modem.bin[0..G#410] (the table of contents with its signature) → its ack G#C11B, then G#A11D → G#C11D. The C11B the capture showed "unprompted" is that ack: the capture had missed the one A11B frame, ferros never sent it, and the CP waited for it and dropped everything after.
    if !step(rep, "TOC start", command(&mut seq, 0xA110, &[0, 0], 2000)) {
        return;
    }
    let toc_len = 0x410usize.min(first.len());
    let toc_bytes = first[..toc_len].to_vec();
    match send_data(&mut seq, 1, toc_len as u32, &mut |off: u64, out: &mut [u8]| {
        out.copy_from_slice(&toc_bytes[off as usize..off as usize + out.len()]);
        Ok(())
    }, &mut Spent::default()) {
        Ok(f) => line(rep, alloc::format!("TOC sent in A#{f} frame, acked (G#C11B)\n")),
        Err(e) => return line(rep, alloc::format!("TOC data: {e}\n")),
    }
    if !step(rep, "TOC done", command(&mut seq, 0xA11D, &[0, 0], 2000)) {
        return;
    }
    line(rep, alloc::format!("stage 1 (TOC) complete (G#C11D)\n"));
    for &(name, s) in &secs {
        let base = s.offset as u64;
        // Each frame's bytes out of the reader's buffers (a modem.bin cut off inside a section the TOC says is whole fails the reader's read, and the section with it: never stale bytes to the CP).
        let r = send_section(rep, &mut seq, s.id, s.size, |off, out| feed.read(base + off, out));
        if !step(rep, name, r) {
            return;
        }
        if name == "MAIN" {
            // The TOC's CRC for MAIN, forwarded as the daemon does (G#A321).
            let mut b = alloc::vec::Vec::new();
            b.extend_from_slice(&0u16.to_le_bytes());
            b.extend_from_slice(&s.crc.to_le_bytes());
            // Its answer is G#C3n0, not the G#C3n1 the generic Axxx → Cxxx rule gives (cbd waits for C320 after A321; 2026-10-24 night it came). n is MAIN's TOC number: 2 on the S5300, 3 on the S5400.
            let n = ((s.id & 0xF) << 4) as u16;
            if let Err(e) = send_frame(&mut seq, 0xA301 | n, &b) {
                return line(rep, alloc::format!("MAIN CRC: {e}\n"));
            }
            match recv_frame(4000) {
                Ok(c) if c == 0xC300 | n => line(rep, alloc::format!("MAIN CRC accepted (G#{c:04X})\n")),
                Ok(c) => return line(rep, alloc::format!("MAIN CRC: got G#{c:04X}, expected G#{:04X}\n", 0xC300 | n)),
                Err(e) => return line(rep, alloc::format!("MAIN CRC: {e}\n")),
            }
        }
    }
    drop(feed);
    line(rep, alloc::format!("read beside the frames: G#{:X} bytes in A#{} partition reads of up to G#{FEED_CHUNK:X}, A#{} ms of the reader's time\n", hi - (lo & !0xFFF), FEED_CALLS.load(core::sync::atomic::Ordering::Relaxed), FEED_TICKS.load(core::sync::atomic::Ordering::Relaxed) * 1000 / crate::hw::freq()));
    if ferros_sys::komodo() {
        // The RF configuration and the NV, in the TOC's order; the NV's contents are never logged.
        for (name, id, v) in &after {
            let r = send_section(rep, &mut seq, *id, v.len() as u32, |off, out| {
                out.copy_from_slice(&v[off as usize..off as usize + out.len()]);
                Ok(())
            });
            if !step(rep, name, r) {
                return;
            }
            line(rep, alloc::format!("{name}: section A#{id} taken\n"));
        }
        *seq_out = Some(seq);
        line(rep, alloc::format!("the image's sections, RF_CFG and the three NV sections loaded in A#{} ms (TOC to the last NV answer)\n", since_us(t_dl) / 1000));
        return line(rep, alloc::format!("cp2ap_msg G#{:X}, cp2ap_status G#{:X}, boot_stage G#{:X}\n", rd(IPC + 0x804), rd(IPC + 0x80C), rd(BOOT_STAGE)));
    }
    // The three NV sections in the captured order (NV_NORM 5, NV_PROT 6, REPLAY sent as section 7), straight from the f2fs files; their contents are never logged.
    for (path, id, v) in &nv {
        let r = send_section(rep, &mut seq, *id, v.len() as u32, |off, out| {
            out.copy_from_slice(&v[off as usize..off as usize + out.len()]);
            Ok(())
        });
        if !step(rep, path, r) {
            return;
        }
    }
    // Stage 7 stops here; stage 8 sends START (G#A400, the owner's go 2026-10-26: data only) from the frame counter left here.
    *seq_out = Some(seq);
    line(rep, alloc::format!("MAIN, VSS, APM and the three NV sections loaded in A#{} ms (TOC to the last NV answer)\n", since_us(t_dl) / 1000));
    line(rep, alloc::format!("cp2ap_msg G#{:X}, cp2ap_status G#{:X}, boot_stage G#{:X}\n", rd(IPC + 0x804), rd(IPC + 0x80C), rd(BOOT_STAGE)));
}

/// Stage 8: START, then ten seconds of watching what the CP's main firmware does, answering nothing (MODEM-BOOT-RECON.md: after G#C400 the CP raises INIT_START, then PHONE_START, then opens channel G#29, the remote-file service). The owner cleared START and data bring-up on 2026-10-26; voice, SMS, MMS and emergency calls stay untouched. This is the first look, to measure before answering: every change of the CP's message and status words, its two GPIO lines and the boot stage, and every frame on the RAW and FMT rings (channel, length, first bytes; the paths the CP asks for are not per-unit data), each with its time since START.
fn start_and_watch(rep: &mut Vec<u8>, mut seq: u16) {
    match command(&mut seq, 0xA400, &[0, 0], 4000) {
        Ok(()) => line(rep, alloc::format!("START acked (G#C400): the main firmware runs\n")),
        Err(e) => return line(rep, alloc::format!("START: {e}\n")),
    }
    let t0 = now();
    let sample = || [rd(IPC + 0x804), rd(IPC + 0x80C), rd(BOOT_STAGE), PHONE_ACTIVE.get() as u32, CP2AP_WAKEUP.get() as u32];
    let names = ["cp2ap_msg", "cp2ap_status", "boot_stage", "PHONE_ACTIVE", "CP2AP_WAKEUP"];
    let mut last = sample();
    line(rep, alloc::format!("t=0: cp2ap_msg G#{:X} cp2ap_status G#{:X} boot_stage G#{:X} PHONE_ACTIVE {} CP2AP_WAKEUP {}\n", last[0], last[1], last[2], last[3], last[4]));
    let (mut changes, mut frames) = (0u32, 0u32);
    while since_us(t0) < 10_000_000 {
        
        let now_s = sample();
        for k in 0..5 {
            if now_s[k] != last[k] && changes < 64 {
                line(rep, alloc::format!("t={} ms: {} G#{:X} -> G#{:X}\n", since_us(t0) / 1000, names[k], last[k], now_s[k]));
                changes += 1;
            }
        }
        last = now_s;
        for (name, base, len_max, headr, tailr) in [("raw", RX_RING, RX_RING_LEN, RXQ_HEAD, RXQ_TAIL), ("fmt", FMT_RX_RING, FMT_RX_RING_LEN, FMT_RXQ_HEAD, FMT_RXQ_TAIL)] {
            let head = rd(headr);
            let tail = rd(tailr);
            // The CP resets the rings at START; a cursor outside its ring is not ours to walk, only to report once.
            if head >= len_max || tail >= len_max || head == tail {
                continue;
            }
            let at = |o: u32| rd8(base + ((tail + o) % len_max) as usize);
            if at(0) != 0xCD || at(1) != 0xAB {
                if frames < 64 {
                    line(rep, alloc::format!("t={} ms: {name} head {head} tail {tail}, no frame header (G#{:02X}{:02X}); left as is\n", since_us(t0) / 1000, at(1), at(0)));
                    frames += 1;
                }
                continue;
            }
            let flen = (at(6) as u32 | (at(7) as u32) << 8).max(12);
            let ch = at(8);
            if frames < 64 {
                let n = (flen - 12).min(32);
                let mut hex = alloc::string::String::new();
                let mut txt = alloc::string::String::new();
                for i in 0..n {
                    let b = at(12 + i);
                    hex.push_str(&alloc::format!("{b:02X}"));
                    txt.push(if (0x20..0x7F).contains(&b) { b as char } else { '.' });
                }
                line(rep, alloc::format!("t={} ms: {name} frame ch G#{ch:02X} len A#{flen}: {hex} |{txt}|\n", since_us(t0) / 1000));
                frames += 1;
            }
            wr(tailr, (tail + ((flen + 7) & !7)) % len_max);
            let msi = rd(DBI + 0x830);
            if msi != 0 {
                wr(DBI + 0x830, msi);
            }
        }
        us(500);
    }
    line(rep, alloc::format!("watched 10 s: A#{changes} changes, A#{frames} frames logged; nothing answered (diag modem off powers the CP down)\n"));
}

// ---------------------------------------------------------------------------
// Stage 9: the post-START IPC handshake (MODEM-BOOT-RECON.md step 5-7; link_device.c cmd_init_start_handler 457-520, cmd_phone_start_handler 526-640).
//
// After START the CP's main firmware raises INIT_START on cp2ap_msg (observed G#83 -> G#C1 ~370 ms in). On husky the link has no LINK_ATTR_SBD_IPC, so the INIT_START handler skips the whole SBD link and is just: set the AP capabilities, answer PIF_INIT_DONE. The CP then raises PHONE_START (G#C8); the AP checks capabilities (AP caps that the CP lacks crash it — so claim nothing, 0, which passes), re-inits the legacy link and answers INIT_END (G#C2). rild_ready gates INIT_END on Linux (the RIL daemon must have the channels open); ferros is the RIL, so it answers unconditionally. This first cut does NOT set up pktproc (the DL direct ring in G#E800_0000) — it is a measure-first step to see whether the CP reaches ONLINE on the handshake alone or needs the ring before it will proceed; pktproc and the data path come next.

const CP2AP_MSG: usize = IPC + 0x804;
/// The capability words (link_device.c 3922-3928): per part, the AP's then the CP's, 4 bytes each — AP part 0 at G#A0, CP part 0 at G#A4, AP part 1 at G#A8, CP part 1 at G#AC.
const CAP_AP: usize = IPC + 0xA0;
const CAP_CP: usize = IPC + 0xA4;

/// cmd2int (link_device_memory.h): INT_VALID (G#80) | CMD_VALID (G#40) | cmd — matches the observed INIT_START G#C1.
const fn cmd2int(cmd: u16) -> u16 {
    0xC0 | (cmd & 0x3F)
}
const INIT_START: u16 = cmd2int(0x01);
const INIT_END: u16 = cmd2int(0x02);
const PHONE_START: u16 = cmd2int(0x08);
const CRASH_EXIT: u16 = cmd2int(0x09);
const PIF_INIT_DONE: u16 = cmd2int(0x0D);

/// Send an IPC command to the CP (pcie_send_ap2cp_irq, link_device.c:2686): the command word into ap2cp_msg, then the message doorbell. Unlike the boot channel, the IPC handshake is driven entirely by this msg + doorbell, not the RAW ring.
fn ap2cp_cmd(cmd: u16) {
    wr(AP2CP_MSG, cmd as u32);
    unsafe { core::arch::asm!("dsb sy") };
    ring_doorbell(DB_MSG);
    unsafe { core::arch::asm!("dsb sy") };
}

/// A CP->AP value on cp2ap_msg carries a command when CMD_VALID (G#40) is set (G#83 data-signals do not); the command byte is the low six bits.
fn is_cmd(v: u16) -> bool {
    v & 0x40 != 0
}

/// Stage 9 answers the handshake bare; stage 10 on (`full`) does what Linux does around it — the pktproc DL rings at INIT_START, the legacy-link reset at PHONE_START. True once a full handshake is through: the CP is online for the watch or the service.
fn start_and_handshake(rep: &mut Vec<u8>, mut seq: u16, full: bool, probe: u8) -> bool {
    match command(&mut seq, 0xA400, &[0, 0], 4000) {
        Ok(()) => line(rep, alloc::format!("START acked (G#C400): the main firmware runs\n")),
        Err(e) => {
            line(rep, alloc::format!("START: {e}\n"));
            return false;
        }
    }
    let t0 = now();
    let mut answered_init_start = false;
    let mut phone_started = false;
    let mut last_cmd = 0u16;
    // Stage 10 stops answering at INIT_END and hands over to the watch; stage 9 keeps polling its 12 s.
    while since_us(t0) < 12_000_000 && !(full && phone_started) {
        
        let v = rd(CP2AP_MSG) as u16;
        let msi = rd(DBI + 0x830);
        if msi != 0 {
            wr(DBI + 0x830, msi);
        }
        if is_cmd(v) && v != last_cmd {
            last_cmd = v;
            line(rep, alloc::format!("t={} ms: cp2ap_msg command G#{v:X}\n", since_us(t0) / 1000));
            match v {
                INIT_START if !answered_init_start => {
                    if full {
                        pktproc_init();
                        line(rep, alloc::format!("  pktproc: A#{PP_QUEUES} DL queues of A#{PP_NUM_DESC} descriptors, A#{} buffers posted each\n", PP_NUM_DESC - 1));
                    }
                    // Capabilities: none up to stage G#10 ((ap ^ cp) & ap == 0 passes the CP's check whatever it supports, link_device.c:585). From G#11, G#3 as Android's driver really claims (its live info_region, 2026-10-29: PKTPROC_UL and CH_EXTENSION, added by set_ap_capabilities for the compiled-in features although the DT lists 0), with the UL rings laid out.
                    let caps = if full && probe >= 7 { pktproc_ul_create(); 3 } else { 0 };
                    wr(CAP_AP, caps);
                    wr(CAP_AP + 8, 0);
                    unsafe { core::arch::asm!("dsb sy") };
                    ap2cp_cmd(PIF_INIT_DONE);
                    answered_init_start = true;
                    line(rep, alloc::format!("  -> PIF_INIT_DONE (G#{PIF_INIT_DONE:X}) sent, caps G#{caps:X}\n"));
                }
                PHONE_START if !phone_started => {
                    if full {
                        line(rep, alloc::format!("  CP capabilities: part 0 G#{:X}, part 1 G#{:X}\n", rd(CAP_CP), rd(CAP_CP + 8)));
                        legacy_init();
                        if probe >= 7 {
                            pktproc_ul_init();
                            line(rep, alloc::format!("  pktproc UL: CP quota A#{}, end-bit owner A#{}\n", rd(PP_UL_INFO + 4) & 0xFFFF, rd(PP_UL_INFO) >> 24 & 1));
                        }
                    }
                    ap2cp_cmd(INIT_END);
                    phone_started = true;
                    line(rep, alloc::format!("  -> INIT_END (G#{INIT_END:X}) sent; PHONE_ACTIVE {}\n", PHONE_ACTIVE.get() as u32));
                }
                CRASH_EXIT => {
                    line(rep, alloc::format!("  CP raised CRASH_EXIT (G#{CRASH_EXIT:X}): the handshake was refused; see the FMT ring and cp2ap_status\n"));
                    break;
                }
                _ => {}
            }
        }
        us(500);
    }
    line(rep, alloc::format!("handshake over: INIT_START {}, PHONE_START {}, cp2ap_msg G#{:X} cp2ap_status G#{:X} PHONE_ACTIVE {} CP2AP_WAKEUP {}\n",
        if answered_init_start { "answered" } else { "never seen" },
        if phone_started { "answered with INIT_END" } else { "never seen" },
        rd(CP2AP_MSG), rd(IPC + 0x80C), PHONE_ACTIVE.get() as u32, CP2AP_WAKEUP.get() as u32));
    full && phone_started
}

// ---------------------------------------------------------------------------
// Stage 10: the DL packet rings (pktproc), the legacy link, and the first look at what an online CP says.
//
// pktproc (link_rx_pktproc.c pktproc_create / pktproc_init; DT zuma-cp-s5300-sit.dtsi 139-183): G#E800_0000 holds a G#1000 info region, then the sktbuf descriptors, then from +G#10_0000 the G#1B0_0000 of packet buffers, four queues a quarter each. The CP sees the region at G#2000_0000. Linux maps each queue's buffers through the HSI1 SysMMU at IOVA = the buffer's own place in this region (cpif_pcie_iommu_map_va: src_pa = q_buff_pbase + stride × index); with the SysMMU in bypass that IOVA is the physical address, so ferros posts the region's own buffers in place. The region is Device memory in the cache map (cachemap.rs: every block of that GiB outside the surfaces), so the CP's writes need no maintenance.

const PKTPROC: usize = 0xE800_0000;
const PP_CP_BASE: u32 = 0x2000_0000;
const PP_DESC: u32 = 0x1000;
const PP_BUFF: u32 = 0x10_0000;
const PP_BUFF_LEN: u32 = 0x1B0_0000;
const PP_QUEUES: u32 = 4;
const PP_MAX_PACKET: u32 = 1584;
/// One buffer per descriptor, 2 KiB apart: Linux's stride is 1584 plus the skb front padding and shared info, rounded up to a power of two (pktproc_adjust_size), which is this; on bare metal it is ours to pick, and a power of two keeps the index a shift.
const PP_STRIDE: u32 = 1 << 11;
const PP_Q_BUFF: u32 = PP_BUFF_LEN / PP_QUEUES;
const PP_NUM_DESC: u32 = PP_Q_BUFF / PP_STRIDE;
const PP_DESC_LEN: u32 = 16;
/// Sktbuf descriptor control bits (byte 5 of the first u64) and status (byte 6).
const PP_HEAD: u64 = 0x80 << 40;
const PP_RINGEND: u64 = 0x08 << 40;
const PP_DONE: u64 = 0x01 << 48;

fn wr64(a: usize, v: u64) {
    crate::hw::win_wr64(a, v)
}
fn rd64(a: usize) -> u64 {
    crate::hw::win_rd64(a)
}
/// `pktproc_q_info` i: 20 bytes from +4 — cp_desc_pbase, num_desc, cp_buff_pbase, fore_ptr, rear_ptr.
const fn pp_qinfo(q: u32) -> usize {
    PKTPROC + 4 + 20 * q as usize
}
const fn pp_desc(q: u32, i: u32) -> usize {
    PKTPROC + (PP_DESC + (q * PP_NUM_DESC + i) * PP_DESC_LEN) as usize
}
/// The CP's address of queue q's buffer i (the descriptor's cp_data_paddr) and where the AP reads it.
const fn pp_buf_cp(q: u32, i: u32) -> u32 {
    PP_CP_BASE + PP_BUFF + q * PP_Q_BUFF + i * PP_STRIDE
}
const fn pp_buf_ap(q: u32, i: u32) -> usize {
    PKTPROC + (PP_BUFF + q * PP_Q_BUFF + i * PP_STRIDE) as usize
}

/// Post queue q's buffer i: its address, HEAD on the first, RINGEND on the last; status and length cleared.
fn pp_post(q: u32, i: u32) {
    let mut d = pp_buf_cp(q, i) as u64;
    if i == 0 {
        d |= PP_HEAD;
    }
    if i == PP_NUM_DESC - 1 {
        d |= PP_RINGEND;
    }
    wr64(pp_desc(q, i) + 8, 0);
    wr64(pp_desc(q, i), d);
}

/// pktproc_create's info header plus pktproc_init: every descriptor cleared, each queue's entry written, every buffer but one posted (a ring of n holds n - 1, `circ_get_space`), fore_ptr after them. No doorbell — the CP reads the header when it starts the rings.
fn pktproc_init() {
    for a in (PKTPROC..PKTPROC + (PP_DESC + PP_QUEUES * PP_NUM_DESC * PP_DESC_LEN) as usize).step_by(8) {
        wr64(a, 0);
    }
    // num_queues[3:0], desc_mode[5:4] 1 = sktbuf, irq_mode[7:6] 1 = a vector per queue (pktproc_dl_use_exclusive_irq), max_packet_size[23:8].
    wr(PKTPROC, PP_QUEUES | 1 << 4 | 1 << 6 | PP_MAX_PACKET << 8);
    for q in 0..PP_QUEUES {
        wr(pp_qinfo(q), PP_CP_BASE + PP_DESC + q * PP_NUM_DESC * PP_DESC_LEN);
        wr(pp_qinfo(q) + 4, PP_NUM_DESC);
        wr(pp_qinfo(q) + 8, pp_buf_cp(q, 0));
        wr(pp_qinfo(q) + 16, 0);
        for i in 0..PP_NUM_DESC - 1 {
            pp_post(q, i);
        }
        unsafe { core::arch::asm!("dsb sy") };
        wr(pp_qinfo(q) + 12, PP_NUM_DESC - 1);
    }
    unsafe { core::arch::asm!("dsb sy") };
}

// The UL packet rings (link_tx_pktproc.c pktproc_create_ul / pktproc_init_ul; DT pktproc_ul_*): at G#E800_0000 + G#1C0_0000 an info header {u32 num_queues[3:0] | mode | max_packet_size | end_bit_owner[24]; u32 cp_quota; then 20-byte queue entries {cp_desc_pbase, num_desc, cp_buff_pbase, fore_ptr, rear_ptr}}, 32-byte descriptors from +G#1C0_1000, buffers from +G#1C9_0000 (G#37_0000, half a queue). Queue 0 is the high-priority (ACK) queue, 1 KiB buffers (roundup_pow_of_two(512 + 76)), queue 1 2 KiB: 1760 and 880 descriptors, as Android's sysfs shows. The AP writes the queue count at create and the queue entries at PHONE_START; the CP fills the rest of the header.
const PP_UL_INFO: usize = PKTPROC + 0x1C0_0000;
const PP_UL_DESC: u32 = 0x1C0_1000;
const PP_UL_BUFF: u32 = 0x1C9_0000;
const PP_UL_Q_BUFF: u32 = 0x37_0000 / 2;
const PP_UL_PKT: [u32; 2] = [1 << 10, 1 << 11];

fn pktproc_ul_create() {
    for a in (PP_UL_INFO..PP_UL_INFO + 0x1000).step_by(8) {
        wr64(a, 0);
    }
    let desc_end = PKTPROC + (PP_UL_DESC + PP_UL_Q_BUFF / PP_UL_PKT[0] * 32 + PP_UL_Q_BUFF / PP_UL_PKT[1] * 32) as usize;
    for a in (PKTPROC + PP_UL_DESC as usize..desc_end).step_by(8) {
        wr64(a, 0);
    }
    wr(PP_UL_INFO, 2);
    unsafe { core::arch::asm!("dsb sy") };
}

fn pktproc_ul_init() {
    let mut desc = PP_UL_DESC;
    for q in 0..2u32 {
        let n = PP_UL_Q_BUFF / PP_UL_PKT[q as usize];
        let e = PP_UL_INFO + 8 + 20 * q as usize;
        wr(e, PP_CP_BASE + desc);
        wr(e + 4, n);
        wr(e + 8, PP_CP_BASE + PP_UL_BUFF + q * PP_UL_Q_BUFF);
        wr(e + 12, 0);
        wr(e + 16, 0);
        desc += n * 32;
    }
    unsafe { core::arch::asm!("dsb sy") };
}

/// The rmnet channels: rmnet0..29 are SIT channels 181..210 (EXYNOS_CH_EX_ID_PDP_0), and a data call with id `cid` is rmnet(cid - 1) (Android's radio log, 2026-10-29: cid 17 on rmnet16).
const CH_PDP_0: u8 = 181;
/// UL packets go on the normal queue (1, 2 KiB buffers): the high-priority one carries TCP ACKs only (DT pktproc_ul_hiprio_ack_only).
const PP_UL_NORM: u32 = 1;
/// The DT's pktproc_ul_padding_required: each packet's size is written 76 bytes longer than the packet (CP_PADDING, link_tx_pktproc.c).
const PP_UL_PAD: u32 = 76;

/// One packet up on UL queue `PP_UL_NORM` (pktproc_send_pkt_to_cp, then the fore pointer and SEND_DATA): the packet into the buffer at the queue's fore pointer, its descriptor {data_size, total_pkt_size, sktbuf_point (the buffer's CP address), last_desc 1 (the end bit is the AP's: end_bit_owner 0), lcid = the call's channel}, fore + 1, then the SEND_DATA message and the doorbell.
fn pktproc_ul_send(ch: u8, pkt: &[u8]) -> Result<(), alloc::string::String> {
    ap_wake()?;
    let q = PP_UL_NORM;
    let e = PP_UL_INFO + 8 + 20 * q as usize;
    let n = rd(e + 4);
    let (fore, rear) = (rd(e + 12), rd(e + 16));
    // The pointers live in shared memory the CP writes (rear): out of range they would put the packet outside the queue's buffers, so nothing is written; fore + 1 meeting rear is a full queue.
    if fore >= n || rear >= n || (fore + 1) % n == rear {
        return Err(alloc::format!("UL queue {q} full or bad: fore {fore} rear {rear} of {n}"));
    }
    // Our own packets; one longer than a buffer is a bug: fail loud.
    assert!(pkt.len() <= PP_UL_PKT[q as usize] as usize);
    let off = PP_UL_BUFF + q * PP_UL_Q_BUFF + fore * PP_UL_PKT[q as usize];
    for (i, &b) in pkt.iter().enumerate() {
        wr8(PKTPROC + off as usize + i, b);
    }
    let desc0: u32 = (0..q).map(|k| PP_UL_Q_BUFF / PP_UL_PKT[k as usize] * 32).sum();
    let d = PKTPROC + (PP_UL_DESC + desc0 + fore * 32) as usize;
    let size = pkt.len() as u32 + PP_UL_PAD;
    wr(d, size);
    wr(d + 4, size);
    wr64(d + 8, (PP_CP_BASE + off) as u64);
    wr(d + 16, 1);
    wr(d + 20, (ch as u32) << 8);
    wr(d + 24, 0);
    wr(d + 28, 0);
    unsafe { core::arch::asm!("dsb sy") };
    wr(e + 12, (fore + 1) % n);
    unsafe { core::arch::asm!("dsb sy") };
    wr(AP2CP_MSG, INT_SEND_DATA);
    unsafe { core::arch::asm!("dsb sy") };
    ring_doorbell(DB_MSG);
    Ok(())
}

/// An IPv6 router solicitation from the link-local address fe80::<iid> to all routers (no source link-layer option: the PDN has no link layer), the packet that asks the PDN's gateway for its router advertisement. The interface id is the network's (3GPP TS 29.061 11.2.1.3.2: the UE builds its link-local address from it).
fn router_solicitation(iid: &[u8; 8]) -> [u8; 48] {
    let mut p = [0u8; 48];
    p[0] = 0x60;
    p[5] = 8;
    p[6] = 58;
    p[7] = 255;
    p[8] = 0xFE;
    p[9] = 0x80;
    p[16..24].copy_from_slice(iid);
    p[24] = 0xFF;
    p[25] = 0x02;
    p[39] = 0x02;
    p[40] = 133;
    icmp6_checksum(&mut p);
    p
}

/// A public IPv6 resolver (Google's, 2001:4860:4860::8888) that answers echo requests: the far end for the first round trip over the data call.
const PING_TARGET: [u8; 16] = [0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88];

/// One ICMPv6 echo request (id 1, sequence 0, 8 bytes of payload) from the call's address to `dst`, hop limit 64 (as everything ferros sends on the call: payloads/ip `HOP_WAN`).
fn echo_request(src: &[u8; 16], dst: &[u8; 16]) -> [u8; 56] {
    let mut p = [0u8; 56];
    p[0] = 0x60;
    p[5] = 16;
    p[6] = 58;
    p[7] = 64;
    p[8..24].copy_from_slice(src);
    p[24..40].copy_from_slice(dst);
    p[40] = 128;
    p[45] = 1;
    p[48..56].copy_from_slice(b"ferros\0\0");
    icmp6_checksum(&mut p);
    p
}

/// The ICMPv6 checksum of an IPv6 packet with no extension headers (the message from byte 40): the one's-complement sum of the pseudo-header (both addresses, the upper-layer length, next header 58) and the message, carries folded back in, written at bytes 42-43.
fn icmp6_checksum(p: &mut [u8]) {
    let n = p.len() - 40;
    let mut s: u32 = n as u32 + 58;
    for i in (8..p.len()).step_by(2) {
        s += u16::from_be_bytes([p[i], p[i + 1]]) as u32;
    }
    while s >> 16 != 0 {
        s = (s & 0xFFFF) + (s >> 16);
    }
    p[42..44].copy_from_slice(&(!(s as u16)).to_be_bytes());
}

/// init_legacy_link (link_device_memory_legacy.c 228-268): magic and mem_access dropped, the FMT and RAW cursors (IPC+G#8..G#24) zeroed, then magic G#AA (MEM_IPC_MAGIC) and mem_access 1.
fn legacy_init() {
    wr(IPC, 0);
    wr(IPC + 4, 0);
    for a in (IPC + 0x8..IPC + 0x28).step_by(4) {
        wr(a, 0);
    }
    unsafe { core::arch::asm!("dsb sy") };
    wr(IPC, 0xAA);
    wr(IPC + 4, 1);
    unsafe { core::arch::asm!("dsb sy") };
}

// ---------------------------------------------------------------------------
// The RIL's wire (decoded 2026-10-29 from the vendor image's vendor.radio.protocol.sit.base.so and .stream.so, whose builders are exported): each RIL message is one SIT link frame on FMT channel 245 (`umts_ipc0`; 246 is the second), its payload an RCM message — u8 type (0 request, 1 response, 2 indication), u8 0, u16 id, u16 total length, then for a request a u32 token and two zero bytes (a response puts its error byte after the token), an indication only two zero bytes: a 12-byte header, 8 for an indication. Then the parameters. Tokens count up from 0 (TokenGen). Ids from `rcmMsgToString`: SIT_GET_RADIO_POWER G#801, SIT_SET_RADIO_POWER G#800 (u32 state 2 on, 1 off, then two option bytes), SIT_IND_RADIO_STATE_CHANGED G#802, SIT_IND_RADIO_READY G#803, SIT_SET_INITIAL_ATTACH_APN G#603, SIT_SETUP_DATA_CALL G#600, SIT_IND_DATA_CALL_LIST_CHANGED G#604.

const FMT_TXQ_HEAD: usize = IPC + 0x8;
const FMT_TXQ_TAIL: usize = IPC + 0xC;
const FMT_TX_RING: usize = IPC + 0x1000;
const FMT_TX_RING_LEN: u32 = 0x1000;
const CH_FMT0: u8 = 245;
/// `mask2int(MASK_SEND_FMT)` (link_device_memory.h: SEND_FMT G#2, SEND_RAW G#1, INT_VALID G#80): what the AP writes to ap2cp_msg after putting frames in the FMT ring.
const INT_SEND_FMT: u32 = 0x82;
const SIT_GET_RADIO_POWER: u16 = 0x0801;
const SIT_SET_RADIO_POWER: u16 = 0x0800;
const SIT_GET_PS_REG_STATE: u16 = 0x0701;
/// The network the stack is on (ProtocolNetworkBuilder::BuildOperator: no parameters; the reply read in the service for `cell`).
const SIT_GET_OPERATOR: u16 = 0x0702;
const SIT_GET_SIM_STATUS: u16 = 0x0200;
const SIT_SET_PS_SERVICE: u16 = 0x0710;
const SIT_SET_INITIAL_ATTACH_APN: u16 = 0x0603;
const SIT_SET_DATA_PROFILE: u16 = 0x0613;
/// The signal now (ProtocolMiscBuilder::GetSignalStrength: no parameters) and the screen's state (SetScreenState: one u32, 1 on), the ids read from rcmMsgToString's table on 2026-11-09.
const SIT_GET_SIGNAL_STRENGTH: u16 = 0x0900;
const SIT_SET_SCREEN_STATE: u16 = 0x0902;

/// One data profile (SIT_SET_DATA_PROFILE, 246 bytes with the header: ProtocolPsBuilder::BuildSetDataProfile): G#C profile id (-1 for profiles the framework does not number), G#10 the APN [101], G#75 PDP type, G#76 roaming PDP type (1 IP, 2 IPV6, 3 IPV4V6), G#77 auth, G#78 user [50], G#AA password [50], G#DD max-connection time, G#E1 max connections, G#E5 wait time, G#E9 enabled, G#EA the APN types (1 default, 2 MMS, 4 SUPL, 8 DUN, G#10 HIPRI, G#20 FOTA, G#40 IMS, G#80 CBS, G#100 IA, G#200 emergency), G#EE the network types bitmap.
struct DataProfile {
    id: u32,
    apn: &'static [u8],
    pdp: u8,
    roaming: u8,
    auth: u8,
    max_time: u32,
    max_conns: u32,
    types: u32,
    networks: u32,
}

/// Verizon's profile table, as Android's RIL sends it for this SIM (the kprobe trace of cpif txq_write, 2026-10-29): public carrier settings, the same on every Verizon line. IMS (id 2) is the attach profile (types IMS | IA).
const VZW_PROFILES: [DataProfile; 6] = [
    DataProfile { id: 0xFFFF_FFFF, apn: b"internet", pdp: 3, roaming: 1, auth: 3, max_time: 0, max_conns: 0, types: 0xBF, networks: 0x11F0 },
    DataProfile { id: 0, apn: b"VZWINTERNET", pdp: 3, roaming: 1, auth: 0, max_time: 300, max_conns: 20, types: 0x1D, networks: 0x0014_EE0E },
    DataProfile { id: 3, apn: b"VZWADMIN", pdp: 3, roaming: 1, auth: 0, max_time: 300, max_conns: 20, types: 0x20, networks: 0x0014_EE0E },
    DataProfile { id: 2, apn: b"IMS", pdp: 3, roaming: 2, auth: 0, max_time: 300, max_conns: 20, types: 0x140, networks: 0x0014_4000 },
    DataProfile { id: 4, apn: b"VZWAPP", pdp: 3, roaming: 1, auth: 0, max_time: 300, max_conns: 20, types: 0x82, networks: 0x0014_EE0E },
    DataProfile { id: 0xFFFF_FFFF, apn: b"VZWEMERGENCY", pdp: 3, roaming: 3, auth: 0, max_time: 0, max_conns: 0, types: 0x200, networks: 0 },
];

/// The two profiles Android's RIL sends beside a line's own on the `wildcard` pack (the kprobe trace of cpif txq_write on husky, 2026-12-27, the Hologram line): `ims` (types IMS) and `sos` (types emergency), each unnumbered, IPV4V6 at home and roaming, no network bitmap, no limits.
const IMS_PROFILE: DataProfile = DataProfile { id: 0xFFFF_FFFF, apn: b"ims", pdp: 3, roaming: 3, auth: 0, max_time: 0, max_conns: 0, types: 0x40, networks: 0 };
const SOS_PROFILE: DataProfile = DataProfile { id: 0xFFFF_FFFF, apn: b"sos", pdp: 3, roaming: 3, auth: 0, max_time: 0, max_conns: 0, types: 0x200, networks: 0 };
/// Hologram's table, the same trace: its own `hologram` (types default | HIPRI) first.
const HOLOGRAM_PROFILES: [DataProfile; 3] = [DataProfile { id: 0xFFFF_FFFF, apn: b"hologram", pdp: 3, roaming: 3, auth: 0, max_time: 0, max_conns: 0, types: 0x11, networks: 0 }, IMS_PROFILE, SOS_PROFILE];
/// A line nothing here knows: the two profiles that name no carrier. Not yet tried on a device.
const OTHER_PROFILES: [DataProfile; 2] = [IMS_PROFILE, SOS_PROFILE];

/// What SIT_SET_INITIAL_ATTACH_APN carries beyond its fixed bytes: the APN, the attach context's id, the APN type in the CP's numbering (GetProtocolApnType: 0 default, 1 IMS, 2 emergency) and the roaming PDP type (2 IPV6, 3 IPV4V6).
struct Attach {
    apn: &'static [u8],
    cid: u8,
    kind: u8,
    roaming: u8,
}

/// One line's settings: the carrier's name for the settings page, the carrier pack by its name in the vendor image (`pack_manifest`), the data profiles, the attach message where Android's RIL sends one after the profiles, the internet call's APN and its APN types (none where the line's access point name is not known), and the RATs the data stack may search (SIT_SET_ALLOW_NETWORK's bitmap).
struct Line {
    carrier: Option<&'static str>,
    pack: &'static str,
    profiles: &'static [DataProfile],
    attach: Option<Attach>,
    data: Option<(&'static [u8], u32)>,
    rats: u32,
}

/// Verizon, as Android set this SIM up (the capture of 2026-10-29): the pack `us_vzw`, no attach message (Android's RIL never sends one on this build; the attach APN rides in the profile table, the IMS profile's types carrying IA), the internet call on VZWINTERNET (types default | SUPL | DUN | HIPRI, G#1D), and the RAT mask the CP itself reports unset (GET_ALLOW_NETWORK on a fresh boot, G#403FE).
const VERIZON: Line = Line { carrier: Some("Verizon"), pack: "us_vzw", profiles: &VZW_PROFILES, attach: None, data: Some((b"VZWINTERNET", 0x1D)), rats: 0x0004_03FE };
/// Hologram, as Android set its line up on husky (the capture of 2026-12-27): no row of Android's carrier database matches it, so it takes the pack `wildcard`; the attach message after the profiles (context G#10, type default, IPV4V6 roaming), the internet call on `hologram` (types default | HIPRI, G#11) and the mask G#3FE.
/// With these the line registered as a roamer under ferros and its call came up (husky, 2026-12-27); with the wildcard pack and one profile alone, no attach message and Verizon's mask, it did not register in two minutes.
/// The RAT mask is the one komodo's Android gave both Hologram lines (SIT_SET_ALLOW_NETWORK G#403FE, the frames of 2027-01-01), Verizon's own; it was G#3FE here until then.
const HOLOGRAM: Line = Line { carrier: Some("Hologram"), pack: "wildcard", profiles: &HOLOGRAM_PROFILES, attach: Some(Attach { apn: b"hologram", cid: 0x10, kind: 0, roaming: 3 }), data: Some((b"hologram", 0x11)), rats: 0x0004_03FE };
/// Any other line: the pack `wildcard` (Android's own fallback, cfg.db's regional_fallback) and no access point name, so no attach message and no data call. Not yet tried on a device.
const OTHER: Line = Line { carrier: None, pack: "wildcard", profiles: &OTHER_PROFILES, attach: None, data: None, rats: 0x0000_03FE };

/// The lines that are not the default, by the ICCID's first digits (the issuer's number, the same on every line of that issuer; owner, 2026-12-27: a short table of our own in place of Android's cfg.db, which is SQLite). Verizon's prefix is the one Android's own `iin` table holds for its `us_vzw` pack.
/// Hologram's row stands in for the pool: its access point name will come from whoever issued the profile, and this row goes then.
const LINES: [(&[u8], &Line); 2] = [(b"8914800", &VERIZON), (b"894642", &HOLOGRAM)];

/// A network's name for the settings page, by its code: the three a Hologram line registers on in the US (komodo, 2027-01-01). The CP's own operator reply carries names only sometimes (none for T-Mobile, none for AT&T in ten replies of sixteen), so they are not read.
fn network_name(mcc: u16, mnc: u16) -> Option<&'static str> {
    match (mcc, mnc) {
        (310, 410) => Some("AT&T"),
        (311, 480) => Some("Verizon"),
        (310, 260) => Some("T-Mobile"),
        _ => None,
    }
}

/// The settings for the line whose ICCID begins `iccid` (ASCII digits, as the CP's G#4602 gives them): the table's row, or the default.
fn line_for(iccid: &[u8]) -> &'static Line {
    for (prefix, l) in LINES.iter() {
        if iccid.starts_with(prefix) {
            return l;
        }
    }
    &OTHER
}

/// A profile's 234 parameter bytes (offsets above are into the whole message).
fn data_profile_params(p: &DataProfile) -> Vec<u8> {
    let mut m = alloc::vec![0u8; 0xF6];
    let put = |m: &mut Vec<u8>, off: usize, v: u32| m[off..off + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut m, 0x0C, p.id);
    // The APN field is 101 bytes with its NUL; the table is ours, so a name too long is a bug: fail loud.
    assert!(p.apn.len() <= 100);
    m[0x10..0x10 + p.apn.len()].copy_from_slice(p.apn);
    m[0x75] = p.pdp;
    m[0x76] = p.roaming;
    m[0x77] = p.auth;
    put(&mut m, 0xDD, p.max_time);
    put(&mut m, 0xE1, p.max_conns);
    m[0xE9] = 1;
    put(&mut m, 0xEA, p.types);
    put(&mut m, 0xEE, p.networks);
    m[12..].to_vec()
}
const SIT_GET_STACK_STATUS: u16 = 0x0810;
const SIT_SET_UICC_SUBSCRIPTION: u16 = 0x0249;
const SIT_SET_ALLOW_NETWORK: u16 = 0x074F;
const SIT_SET_NET_AUTO: u16 = 0x0704;
const SIT_SET_NET_MANUAL: u16 = 0x0705;
const SIT_GET_CARRIER_RESTRICTIONS_V2: u16 = 0x0767;
const SIT_OEM_SET_CARRIER_CONFIG_MANIFEST: u16 = 0x4600;
/// The carrier-config root the CP opens its manifest and confseqs under, over the remote-file service (libsitril's CarrierConfigManager path; the Android capture's first remote-file open is `<root>/manifests/<id>`).
const CARRIER_CONFIG_ROOT: &str = "/vendor/firmware/carrierconfig";
/// A carrier pack's manifest id, from the vendor image's own list of them: `manifests_symbolic_link_mapping` under the carrier-config root, text, one pack a line, `<the manifest's name, 40 hex digits> <- <the pack's name>` (269 lines on husky's CP1A.260505.005, `wildcard` and `us_vzw` among them).
/// Read from the image the CP's files come from, so the id is always that image's own.
/// The file is the vendor's: a row that is not 40 hex digits before the arrow is refused by name, and a pack the list does not hold is an error the setup stops on.
fn pack_manifest(pack: &str) -> Result<[u8; 20], alloc::string::String> {
    let file = rfs_vendor_file(&alloc::format!("{CARRIER_CONFIG_ROOT}/manifests_symbolic_link_mapping"))?;
    let text = core::str::from_utf8(&file).map_err(|_| alloc::string::String::from("the pack list is not text"))?;
    for row in text.lines() {
        let Some((name, of)) = row.split_once(" <- ") else { continue };
        if of != pack {
            continue;
        }
        let d = name.as_bytes();
        if d.len() != 40 {
            return Err(alloc::format!("the pack list's row for {pack} is not 40 hex digits"));
        }
        let mut id = [0u8; 20];
        for (o, p) in id.iter_mut().zip(d.chunks(2)) {
            let (Some(hi), Some(lo)) = (hex_digit(p[0]), hex_digit(p[1])) else { return Err(alloc::format!("the pack list's row for {pack} is not 40 hex digits")) };
            *o = (hi << 4 | lo) as u8;
        }
        return Ok(id);
    }
    Err(alloc::format!("the pack list holds no {pack}"))
}

/// SIT_OEM_SET_CARRIER_CONFIG_MANIFEST's parameters (ProtocolMiscBuilder::BuildSetCpCarrierConfig, 532 bytes with the header): u32 root length, the root [256], u32 manifest length, the manifest id as bytes [256] (CarrierManifest::getEncodedManifest: the hex name, two digits a byte).
fn carrier_manifest_params(id: &[u8; 20]) -> Vec<u8> {
    let mut m = alloc::vec![0u8; 0x214 - 12];
    let root = CARRIER_CONFIG_ROOT.as_bytes();
    m[0..4].copy_from_slice(&(root.len() as u32).to_le_bytes());
    m[4..4 + root.len()].copy_from_slice(root);
    m[0x104..0x108].copy_from_slice(&(id.len() as u32).to_le_bytes());
    m[0x108..0x108 + id.len()].copy_from_slice(id);
    m
}
/// Verizon's attach message, sent only by stage f of the diagnostics: Android's own SET_INITIAL_ATTACH_APN on that SIM (the radio log, 2026-10-29) is "IMS", types ims and ia, the attach context 1 (PsService's; 0 is refused with RCM_E_GENERIC_FAILURE), IPV4V6 at home and IPV6 roaming.
const VZW_STAGE_ATTACH: Attach = Attach { apn: b"IMS", cid: 1, kind: 1, roaming: 2 };

/// SIT_SET_INITIAL_ATTACH_APN's 239 parameter bytes (ProtocolPsBuilder::BuildSetInitialAttachApn, 251 bytes with the header), as offsets into the whole message: G#C the attach context's id, G#D 14 (22 when a PDP type is 5), G#E 0, G#F the APN type, G#10 the APN [101], G#75 user [50], G#A7 password [50], G#D9 auth 0 (none), G#DA PDP type 3 (IPV4V6; 1 IP, 2 IPV6), G#DB P-CSCF request 0, G#F8 the roaming PDP type, G#F9 the roaming P-CSCF request 0, the rest 0.
fn initial_attach_params(a: &Attach) -> Vec<u8> {
    let mut m = alloc::vec![0u8; 0xFB];
    m[0xC] = a.cid;
    m[0xD] = 14;
    m[0xF] = a.kind;
    // The APN field is 101 bytes with its NUL; the name is our own constant, so one too long is a bug: fail loud.
    assert!(a.apn.len() <= 100);
    m[0x10..0x10 + a.apn.len()].copy_from_slice(a.apn);
    m[0xDA] = 3;
    m[0xF8] = a.roaming;
    m[12..].to_vec()
}
const SIT_SETUP_DATA_CALL: u16 = 0x0600;
/// The internet PDN's call id, the AP's to give (Android's RIL numbers its calls from G#11; SIT_DEACT_DATA_CALL names the same id). Its APN and APN types are the line's (`Line::data`).
const DATA_CID: u8 = 0x11;

/// SIT_SETUP_DATA_CALL's 971 parameter bytes (983 with the header), as offsets into the whole message, laid out as Android's RIL sends them for its internet call (the kprobe trace of cpif txq_write, 2026-10-29): G#C the call id, G#D the radio technology (14, LTE, in the RIL's numbering), G#10 the APN [101], G#DA PDP type 3 (IPV4V6), G#F1 the APN types (u32), G#F5 2 (u32), G#FC -1 (s32), G#100 0, G#101 -1 (s32), G#105 1, G#106 2 (G#E for VZWAPP), G#10A the APN again. The RIL leaves everything from about G#1F4 on uninitialised (stack bytes, a log line); here it is zero.
fn setup_data_call_params(apn: &[u8], types: u32, cid: u8) -> Vec<u8> {
    let mut m = alloc::vec![0u8; 983];
    m[0xC] = cid;
    m[0xD] = 14;
    // The APN fields are ours; a name too long for them is a bug: fail loud.
    assert!(apn.len() <= 100);
    m[0x10..0x10 + apn.len()].copy_from_slice(apn);
    m[0xDA] = 3;
    m[0xF1..0xF5].copy_from_slice(&types.to_le_bytes());
    m[0xF5..0xF9].copy_from_slice(&2u32.to_le_bytes());
    m[0xFC..0x100].copy_from_slice(&[0xFF; 4]);
    m[0x101..0x105].copy_from_slice(&[0xFF; 4]);
    m[0x105] = 1;
    m[0x106] = 2;
    m[0x10A..0x10A + apn.len()].copy_from_slice(apn);
    m[12..].to_vec()
}
const SIT_SET_PREFERRED_DATA_MODEM: u16 = 0x0740;

/// A mobile country code from its three ASCII digits; 0 (none) for anything that is not three digits.
fn mcc_of(d: [u8; 3]) -> u16 {
    if !d.iter().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    d.iter().fold(0u16, |m, &c| m * 10 + (c - b'0') as u16)
}

/// Names for the ids the data path meets (rcmMsgToString); others print as their number.
fn sit_name(id: u16) -> &'static str {
    match id {
        0x0200 => "GET_SIM_STATUS",
        0x020E => "SIM_CLOSE_CHANNEL",
        0x020F => "SIM_TRANSMIT_APDU_CHANNEL",
        0x0210 => "IND_SIM_STATUS_CHANGED",
        0x0247 => "SIM_OPEN_CHANNEL",
        0x0249 => "SET_UICC_SUBSCRIPTION",
        0x024A => "IND_UICC_SUBSCRIPTION_STATE_CHANGED",
        0x024E => "IND_SIM_SLOT_STATUS_CHANGED",
        0x0600 => "SETUP_DATA_CALL",
        0x0603 => "SET_INITIAL_ATTACH_APN",
        0x0604 => "IND_DATA_CALL_LIST_CHANGED",
        0x0609 => "IND_DATA_STATE_CHANGE",
        0x070E => "IND_NTW_STATE_CHANGED",
        0x070F => "IND_CELL_INFO_LIST",
        0x0717 => "IND_NET_CURRENT_LTE_MODE",
        0x072C => "IND_TOTAL_OOS",
        0x072D => "IND_MCC",
        0x0737 => "IND_RADIO_CAPABILITY",
        0x0742 => "IND_PHYSICAL_CHANNEL_CONFIG",
        0x074A => "IND_REG_FAILED",
        0x0700 => "GET_CS_REG_STATE",
        0x0701 => "GET_PS_REG_STATE",
        0x0702 => "GET_OPERATOR",
        0x0703 => "GET_NTW_MODE",
        0x0704 => "SET_NTW_MODE_AUTO",
        0x070B => "GET_PREFERRED_NTW_TYPE",
        0x0710 => "SET_PS_SERVICE",
        0x0711 => "GET_PS_SERVICE",
        0x074F => "SET_ALLOW_NETWORK",
        0x0750 => "GET_ALLOW_NETWORK",
        0x0740 => "SET_PREFERRED_DATA_MODEM",
        0x0767 => "GET_CARRIER_RESTRICTIONS_V2",
        0x0800 => "SET_RADIO_POWER",
        0x0801 => "GET_RADIO_POWER",
        0x0802 => "IND_RADIO_STATE_CHANGED",
        0x0803 => "IND_RADIO_READY",
        0x0804 => "IND_PHONE_RESET",
        0x0805 => "IND_MODEM_RESTART",
        0x0810 => "GET_STACK_STATUS",
        0x4600 => "OEM_SET_CARRIER_CONFIG_MANIFEST",
        0x4601 => "OEM_IND_4601",
        0x4602 => "OEM_IND_4602",
        0x0905 => "IND_NITZ_TIME_RECEIVED",
        0x0900 => "GET_SIGNAL_STRENGTH",
        0x0902 => "SET_SCREEN_STATE",
        0x0906 => "IND_SIGNAL_STRENGTH",
        0x0D05 => "IND_AIMS_REGISTRATION",
        _ => "",
    }
}

/// Whether a message's parameters may be shown: radio power and state, registration and coverage, signal, SIM card state and data-call state carry no identity. Anything else — SIM files, IMSI, ICCID, IMEI, numbers, SMS, calls, cell ids, location, time — is shown by its header alone.
fn sit_shown(id: u16) -> bool {
    // Network state (G#70E) is left out: after the PLMN it carries the tracking-area code. G#4602 (the carrier-config manifest indication) starts with the SIM's ICCID.
    matches!(id, 0x0210 | 0x0249 | 0x024A | 0x0603 | 0x0604 | 0x0609 | 0x0710 | 0x0717 | 0x072C | 0x0740 | 0x074A | 0x0767 | 0x0800..=0x0805 | 0x0703 | 0x070B | 0x0711 | 0x074F | 0x0750 | 0x0810 | 0x0900 | 0x0902 | 0x0906 |0x4600 | 0x4601)
}

/// The AP's side of the SIT link: each io-device (one per channel here) keeps its own frame counter, its own channel counter, both starting at 1 (`exynos_build_header`), and its own 6-bit multi-frame packet index (`exynos_build_fr_config`); the RCM token counts RIL requests.
struct SitLink {
    frame: [u16; 256],
    ch: [u8; 256],
    packet: [u8; 256],
    token: u32,
}

/// A frame holds at most 2 KiB with its 12-byte header (`ipc_io_device.c`: alloc_size capped at SZ_2K for SIT).
const SIT_FRAME_MAX: usize = 1 << 11;

/// One message into the FMT TX ring (8-byte padding as on RAW), then the SEND_FMT message and the doorbell (link_device.c 860-880). A message longer than one frame goes as a multi-frame packet; see `ring_send`.
fn fmt_send(link: &mut SitLink, ch: u8, payload: &[u8]) -> Result<(), alloc::string::String> {
    ring_send(link, false, ch, payload)
}

/// One message into the FMT or the RAW TX ring. The RAW ring is the boot channel's and, after START, the remote-file service's. A message that fits one frame goes with cfg G#C000 (single); a longer one is cut into frames of `SIT_FRAME_MAX` (`exynos_build_fr_config` + `modify_next_frame`): the first carries cfg (G#80 | packet index) << 8 | the count of frames after it, each next one the count less one, the last its high byte's start bit swapped for the last bit (G#40) and a count of 0. Each frame waits up to 200 ms for ring space once the packet has begun, so a packet is never left half sent while the CP drains.
fn ring_send(link: &mut SitLink, raw: bool, ch: u8, payload: &[u8]) -> Result<(), alloc::string::String> {
    let room = SIT_FRAME_MAX - 12;
    if payload.len() <= room {
        return ring_frame(link, raw, ch, 0xC000, payload);
    }
    let more = (payload.len() - 1) / room;
    link.packet[ch as usize] = (link.packet[ch as usize] + 1) & 0x3F;
    let hi = 0x80 | link.packet[ch as usize] as u16;
    for (k, part) in payload.chunks(room).enumerate() {
        let left = (more - k) as u16;
        let cfg = if left == 0 { (hi & 0x3F | 0x40) << 8 } else { hi << 8 | left };
        let t1 = now();
        let mut r = ring_frame(link, raw, ch, cfg, part);
        while r.is_err() && k > 0 && since_us(t1) < 200_000 {
            nap();
            r = ring_frame(link, raw, ch, cfg, part);
        }
        r?;
    }
    Ok(())
}

/// The link is down because the CP went idle (`Online::step` suspended it, as Android's driver powers the link off then): nothing may go to the CP's BAR until `resume` brings it back.
static LINK_DOWN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The link's last 32 events for the line at a CP's crash (`trace_text`): when (the counter), what, and CP2AP_WAKEUP and PHONE_ACTIVE as they read then. Written by the service's one thread.
static mut TRACE: [(u64, u8, u8, u8); 32] = [(0, 0, 0, 0); 32];
static TRACE_AT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
const TRACE_NAMES: [&str; 9] = ["", "suspend", "down", "resume", "up", "resume failed", "ack on a link up", "wake rose", "wake fell"];

fn trace(what: u8) {
    let k = TRACE_AT.fetch_add(1, core::sync::atomic::Ordering::Relaxed) as usize & 31;
    unsafe { (*(&raw mut TRACE))[k] = (now(), what, CP2AP_WAKEUP.get() as u8, PHONE_ACTIVE.get() as u8) };
}

/// The trace, oldest first: each event's age in ms, its name, and the two lines.
fn trace_text() -> alloc::string::String {
    let end = TRACE_AT.load(core::sync::atomic::Ordering::Relaxed) as usize;
    let mut s = alloc::string::String::new();
    for k in end..end + 32 {
        let (t, what, wake, active) = unsafe { (*(&raw const TRACE))[k & 31] };
        if what != 0 {
            s.push_str(&alloc::format!(" [-A#{} ms {} wake {wake} active {active}]", since_us(t) / 1000, TRACE_NAMES[what as usize]));
        }
    }
    s
}

/// The CP idle and nothing waiting to go up: AP2CP_WAKEUP low and the link down (s5100_poweroff_pcie: AP2CP_WAKEUP 0, then exynos_pcie_poweroff). The CP raises CP2AP_WAKEUP when it next has something for the AP.
/// Whether the service drops the link under an idle CP: not on komodo.
/// Measured there, 2026-12-26: its S5400, once it has a network, resets itself with no word within two seconds of a link drop (PHONE_ACTIVE low A#996 and A#1869 ms after), and with the link never dropped it registered and stayed up for the A#300 s watched; AP2CP_WAKEUP low under a link left up did it no harm (A#23 times, CP up at A#264 s).
/// The cost is the CP kept from its deep sleep; which step of the drop it cannot take is not found yet (docs/oracle/MODEM-BOOT-RECON.md, "The fall follows the link drop").
fn link_suspends() -> bool {
    !ferros_sys::komodo()
}
/// komodo's bit-banged SPMI bus to the CP's chips (its tree's `s5910_bb`: clk gpa3-2, dat gpa3-3 in the alive block, 10 us a half clock), the signalling of Google's `spmi_bit_bang.c` step for step: one register of target `sid` written with the extended long write, true when the target acknowledged.
/// The chips answer only while the CP's power chip is out of its reset and the CP is not running: the CP is the bus's other master and holds the clock low while it runs (measured 2026-12-27: gpa3-2 driven high read low with the CP up), and a CP that fell takes its chips' power with it.
fn spmi_write(sid: u32, reg: u32, val: u32) -> bool {
    const GPA3: usize = GPIO_ALIVE + 0x60;
    let mode = |pin: u32, out: bool| wr(GPA3, (rd(GPA3) & !(0xF << (pin * 4))) | (out as u32) << (pin * 4));
    let set = |pin: u32, high: bool| {
        let v = rd(GPA3 + 4);
        wr(GPA3 + 4, if high { v | 1 << pin } else { v & !(1 << pin) });
    };
    let clk = |h: bool| set(2, h);
    let dat = |h: bool| set(3, h);
    let d = || us(10);
    let pulse = || {
        clk(true);
        d();
        clk(false);
        d();
    };
    // Both lines outputs, low, then the arbitration.
    set(2, false);
    mode(2, true);
    set(3, false);
    mode(3, true);
    d();
    d();
    dat(true);
    for _ in 0..5 {
        d();
    }
    pulse();
    for bit in [false, true] {
        clk(true);
        dat(bit);
        d();
        clk(false);
        d();
    }
    clk(true);
    dat(false);
    mode(3, false);
    d();
    clk(false);
    d();
    for _ in 0..4 {
        pulse();
    }
    clk(true);
    set(3, true);
    mode(3, true);
    d();
    clk(false);
    d();
    dat(false);
    // The sequence start.
    dat(true);
    d();
    dat(false);
    d();
    // The frames, each with odd parity: the command (12 bits), the address (two bytes), the value.
    let frame = |data: u32, bits: u32| {
        let p = (data & ((1 << bits) - 1)).count_ones() + 1 & 1;
        let v = data << 1 | p;
        for k in (0..bits + 1).rev() {
            clk(true);
            dat(v >> k & 1 != 0);
            d();
            clk(false);
            d();
        }
    };
    frame((sid & 0xF) << 8 | 0x30, 12);
    frame(reg >> 8 & 0xFF, 8);
    frame(reg & 0xFF, 8);
    frame(val & 0xFF, 8);
    let park = || {
        clk(true);
        dat(false);
        d();
        mode(3, false);
        clk(false);
        d();
    };
    park();
    clk(true);
    d();
    clk(false);
    let ack = rd(GPA3 + 4) & 1 << 3 != 0;
    d();
    park();
    mode(2, false);
    mode(3, false);
    ack
}
/// The S5910's `on_seq` (komodo's tree: G#211 = G#47, G#236 = G#0E, G#215 = G#7F, G#20E = 0), as Android writes it in every power-on of the CP. A bit for each write acknowledged, the first lowest.
/// Without it a CP that fell by itself never passes its ROM stage again short of a cold restart; with it the next power-on boots (measured 2026-12-27, docs/oracle/MODEM-BOOT-RECON.md "The S5910's on_seq").
fn s5910_on_seq() -> u32 {
    let mut acks = 0;
    for (k, (reg, val)) in [(0x211, 0x47), (0x236, 0x0E), (0x215, 0x7F), (0x20E, 0x00)].into_iter().enumerate() {
        acks |= (spmi_write(5, reg, val) as u32) << k;
    }
    acks
}

fn suspend() {
    trace(1);
    AP2CP_WAKEUP.out(false);
    link_down();
    LINK_DOWN.store(true, core::sync::atomic::Ordering::Relaxed);
    trace(2);
}

/// The link back for a CP that raised CP2AP_WAKEUP: AP2CP_WAKEUP high, the link retrained and the endpoint set up again (the boot link cycle's steps), then the link acknowledgement (s5100_poweron_pcie).
fn resume() -> Result<(), alloc::string::String> {
    trace(3);
    AP2CP_WAKEUP.out(true);
    ms(5);
    let mut rep = Vec::new();
    if !link_tries(&mut rep, 6) || !endpoint(&mut rep) {
        crate::hw::say(&rep);
        trace(5);
        return Err(alloc::format!("the link did not come back"));
    }
    trace(4);
    // The link is back before its acknowledgement is rung: `ring_doorbell` rings nothing while the link is marked down.
    LINK_DOWN.store(false, core::sync::atomic::Ordering::Relaxed);
    unsafe { core::arch::asm!("dsb sy") };
    ring_doorbell(DB_LINK_ACK);
    Ok(())
}

/// Doorbells not rung because the link could not carry them (`ring_doorbell`), for the service's state line.
pub static DOORBELLS_REFUSED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The CP's doorbell (its BAR0, `DOORBELL`) rung with `v`, only on a link that carries it, as Linux's s51xx_pcie_send_doorbell_int asks exynos_pcie_rc_chk_link_status before every doorbell: not while the service has the link suspended (`LINK_DOWN`: its PHY powered down with the isolation released, where even the controller's ELBI stalls the core), and only with the LTSSM (ELBI G#2C8 bits 5:0) from Recovery.Lock (G#D) to L1.Idle (G#14).
/// A write the link cannot carry would wait in the controller with the core in it (WIFI.md "A BAR access that never completes": the kernel's pcie guard ends such a wait by taking the link down). Returns whether it rang; a refusal is counted, and the service sees the CP go quiet and restarts it as for any silence.
fn ring_doorbell(v: u32) -> bool {
    if LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) || !(0xD..=0x14).contains(&(rd(ELBI + 0x2C8) & 0x3F)) {
        DOORBELLS_REFUSED.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        return false;
    }
    wr(DOORBELL.load(core::sync::atomic::Ordering::Relaxed), v);
    true
}

/// Sends given up because the CP left AP2CP_WAKEUP unanswered for the whole second (`ap_wake`), for the service's state line and its line at a CP's crash.
pub static WAKES_UNANSWERED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Before the AP sends: with the link down, AP2CP_WAKEUP high, the CP's CP2AP_WAKEUP awaited (up to a second: s5100_try_gpio_cp_wakeup and the CP's answer), and the link resumed. Then the send may ring the doorbell.
fn ap_wake() -> Result<(), alloc::string::String> {
    if !LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    AP2CP_WAKEUP.out(true);
    let t0 = now();
    while !CP2AP_WAKEUP.get() {
        if since_us(t0) > 1_000_000 {
            WAKES_UNANSWERED.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            return Err(alloc::format!("the CP did not raise CP2AP_WAKEUP"));
        }
        nap();
    }
    resume()
}

/// One frame with link cfg `cfg` into the FMT or the RAW TX ring, then that ring's SEND message and the doorbell.
fn ring_frame(link: &mut SitLink, raw: bool, ch: u8, cfg: u16, payload: &[u8]) -> Result<(), alloc::string::String> {
    ap_wake()?;
    let (ring, len, headr, tailr, int) = if raw { (TX_RING, TX_RING_LEN, TXQ_HEAD, TXQ_TAIL, INT_SEND_DATA) } else { (FMT_TX_RING, FMT_TX_RING_LEN, FMT_TXQ_HEAD, FMT_TXQ_TAIL, INT_SEND_FMT) };
    let total = 12 + payload.len();
    let padded = (total + 7) & !7;
    let head = rd(headr);
    let tail = rd(tailr);
    // The cursors live in shared memory the CP also writes: out of range, or too little room, and nothing is written.
    let free = (tail + len - head - 1) % len;
    if head >= len || tail >= len || (free as usize) < padded {
        return Err(alloc::format!("tx ring full or bad: head {head} tail {tail} need {padded}"));
    }
    link.frame[ch as usize] = link.frame[ch as usize].wrapping_add(1);
    link.ch[ch as usize] = link.ch[ch as usize].wrapping_add(1);
    let (frame, chseq) = (link.frame[ch as usize], link.ch[ch as usize]);
    let hdr = [0xCD, 0xAB, frame as u8, (frame >> 8) as u8, cfg as u8, (cfg >> 8) as u8, total as u8, (total >> 8) as u8, ch, chseq, 0, 0];
    let mut pos = head;
    let mut put = |b: &[u8]| {
        for &x in b {
            wr8(ring + pos as usize, x);
            pos = (pos + 1) % len;
        }
    };
    put(&hdr);
    put(payload);
    put(&[0u8; 8][..padded - total]);
    unsafe { core::arch::asm!("dsb sy") };
    wr(headr, pos);
    unsafe { core::arch::asm!("dsb sy") };
    wr(AP2CP_MSG, int);
    unsafe { core::arch::asm!("dsb sy") };
    ring_doorbell(DB_MSG);
    Ok(())
}

/// A RIL request with the next token on RIL channel `ch` (245 or 246, one per stack); returns the token.
fn sit_request(link: &mut SitLink, ch: u8, id: u16, params: &[u8]) -> Result<u32, alloc::string::String> {
    let tok = link.token;
    link.token = link.token.wrapping_add(1);
    let len = 12 + params.len();
    let mut m = alloc::vec![0u8, 0, id as u8, (id >> 8) as u8, len as u8, (len >> 8) as u8];
    m.extend_from_slice(&tok.to_le_bytes());
    m.extend_from_slice(&[0, 0]);
    m.extend_from_slice(params);
    fmt_send(link, ch, &m)?;
    Ok(tok)
}

// ---------------------------------------------------------------------------
// The modem service on oem_ipc1 (channel 130), Android's /vendor/bin/shared_modem_platform. Its messages are protobuf `modem_svc_message.ModemSvcMessage` (decoded 2026-10-29 from the descriptors embedded in the vendor image's libmodem_svc_proto_legacy_soong.so): {1 type (1 request, 2 response, 3 indication), 2 message_id fixed32, 3 token fixed32, 4 result (0 success), then one payload: 5 modemstat, 6 extendedlog, 7 property, 8 userspacelog, 9 file, 10 temperature, 11 test, 12 uecap_file, 13 push_events}. property_message = {1 read_request {1 property}, 2 read_response {1 value}, 3 write_request {1 property, 2 value}, 4 write_response {}}. A response repeats the request's message_id and token.
// Protobuf is the modem's wire, not a ferros format: read strictly (a malformed message is dropped and logged), written by hand.

const CH_MODEM_SVC: u8 = 130;
/// UE-capability file blocks when the CP names no usable block size: 1 KiB of data a message keeps each one a single SIT frame (under 2 KiB with its headers).
const UECAP_BLOCK: usize = 1 << 10;

/// One protobuf field: number, wire type, the varint/fixed value, and for a length-delimited field its bytes.
#[allow(dead_code)]
struct PbField<'a> {
    num: u32,
    wire: u8,
    val: u64,
    bytes: &'a [u8],
}

fn pb_varint(b: &[u8], p: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for s in 0..10 {
        // The CP's bytes: a varint running off the end of the message is malformed.
        let x = *b.get(*p)?;
        *p += 1;
        v |= ((x & 0x7F) as u64) << (7 * s);
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Every top-level field of a message, or None when it is malformed. Lengths are the CP's, so each is checked against what is left before it is sliced.
fn pb_fields(b: &[u8]) -> Option<Vec<PbField<'_>>> {
    let mut p = 0;
    let mut out = Vec::new();
    while p < b.len() {
        let k = pb_varint(b, &mut p)?;
        let (num, wire) = ((k >> 3) as u32, (k & 7) as u8);
        let f = match wire {
            0 => PbField { num, wire, val: pb_varint(b, &mut p)?, bytes: &[] },
            2 => {
                let n = pb_varint(b, &mut p)? as usize;
                if n > b.len() - p {
                    return None;
                }
                p += n;
                PbField { num, wire, val: 0, bytes: &b[p - n..p] }
            }
            1 | 5 => {
                let n = if wire == 1 { 8 } else { 4 };
                if n > b.len() - p {
                    return None;
                }
                let mut v = [0u8; 8];
                v[..n].copy_from_slice(&b[p..p + n]);
                p += n;
                PbField { num, wire, val: u64::from_le_bytes(v), bytes: &[] }
            }
            _ => return None,
        };
        out.push(f);
    }
    Some(out)
}

fn pb_put_varint(v: &mut Vec<u8>, mut x: u64) {
    while x >= 0x80 {
        v.push(x as u8 | 0x80);
        x >>= 7;
    }
    v.push(x as u8);
}

fn pb_put_bytes(v: &mut Vec<u8>, num: u32, b: &[u8]) {
    pb_put_varint(v, (num as u64) << 3 | 2);
    pb_put_varint(v, b.len() as u64);
    v.extend_from_slice(b);
}

/// Answer one ModemSvcMessage: property writes are acknowledged and kept, property reads answered from what was written (empty otherwise, as an unset Android property reads), anything else logged and left unanswered. Returns the reply's bytes.
fn modem_svc(rep: &mut Vec<u8>, t_ms: u64, body: &[u8], props: &mut Vec<(Vec<u8>, Vec<u8>)>) -> Option<Vec<Vec<u8>>> {
    let Some(top) = pb_fields(body) else {
        line(rep, alloc::format!("t={t_ms} ms: modem_svc: malformed message, dropped\n"));
        return None;
    };
    let get = |n: u32| top.iter().find(|f| f.num == n);
    let (ty, id, token) = (get(1).map(|f| f.val), get(2).map(|f| f.val as u32), get(3).map(|f| f.val as u32).unwrap_or(0));
    let txt = |b: &[u8]| alloc::string::String::from_utf8_lossy(b).into_owned();
    // A userspace log line (payload 8, `UserspaceLogMessage`): shown, not answered.
    if let Some(log) = get(8) {
        line(rep, alloc::format!("t={t_ms} ms: modem_svc log (id A#{}): {}\n", id.unwrap_or(0), txt(log.bytes).trim_matches(|c: char| !c.is_ascii_graphic())));
        return None;
    }
    // A UE-capability file read (payload 12, `UecapFileMessage` {1 read_request {1 size, 2 block_size, 3 file_dir, 4 file_name}, 2 read_response {1 offset, 2 data, 3 result, 4 last_block}}). The directory is UECAP_PATH (3), the modem image's /images/default/uecap; the file is served in the blocks the CP asks for, each a RESPONSE with the request's id, its own token and its own offset, the last one flagged. A file that is not there gets one final block with result 1 (UFM_INTERNAL_ERROR).
    if let (Some(1), Some(id), Some(uc)) = (ty, id, get(12)) {
        let req = pb_fields(uc.bytes)?;
        let rr = req.iter().find(|f| f.num == 1)?;
        let rf = pb_fields(rr.bytes)?;
        let g = |n: u32| rf.iter().find(|f| f.num == n);
        let name = txt(g(4).map(|f| f.bytes).unwrap_or(&[]));
        let file = if name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.') && !name.is_empty() {
            crate::partfs::mount(MODEM_PART).and_then(|mut m| {
                let ino = m.open(&alloc::format!("/images/default/uecap/{name}"))?;
                let mut v = alloc::vec![0u8; (ino.size as usize + 4095) & !4095];
                m.read(&ino, 0, &mut v)?;
                v.truncate(ino.size as usize);
                Ok(v)
            })
        } else {
            Err(alloc::format!("not a plain file name"))
        };
        // The block size is the CP's (read_request field 2; 4000 on this firmware), and block k answers with the request's token + k: the CP books one token per block it expects (its next request's token comes that many later) and Android's shared_modem_platform counts them so (the 2026-10-29 TX trace). The size is the CP's input and lands in the link layer's 8-bit frame count, so a size outside 1..=32 KiB is not trusted and the default block is served.
        let bsz = g(2).map(|f| f.val as usize).filter(|&n| (1..=1 << 15).contains(&n)).unwrap_or(UECAP_BLOCK);
        let block = |k: usize, off: u32, data: &[u8], result: u64, last: bool| {
            let mut resp = Vec::new();
            pb_put_varint(&mut resp, 1 << 3);
            pb_put_varint(&mut resp, off as u64);
            pb_put_bytes(&mut resp, 2, data);
            pb_put_varint(&mut resp, 3 << 3);
            pb_put_varint(&mut resp, result);
            pb_put_varint(&mut resp, 4 << 3);
            pb_put_varint(&mut resp, last as u64);
            let mut inner = Vec::new();
            pb_put_bytes(&mut inner, 2, &resp);
            let mut out = alloc::vec![0x08, 0x02, 0x15];
            out.extend_from_slice(&id.to_le_bytes());
            out.push(0x1D);
            out.extend_from_slice(&token.wrapping_add(k as u32).to_le_bytes());
            // result 0 written out, as Android does.
            out.extend_from_slice(&[0x20, 0x00]);
            pb_put_bytes(&mut out, 12, &inner);
            out
        };
        return Some(match file {
            Ok(v) => {
                line(rep, alloc::format!("t={t_ms} ms: modem_svc uecap read {name} (token A#{token}) -> A#{} bytes from {MODEM_PART} in blocks of A#{bsz}\n", v.len()));
                let n = v.len().div_ceil(bsz).max(1);
                (0..n).map(|k| block(k, (k * bsz) as u32, &v[k * bsz..((k + 1) * bsz).min(v.len())], 0, k + 1 == n)).collect()
            }
            Err(e) => {
                line(rep, alloc::format!("t={t_ms} ms: modem_svc uecap read {name} (token A#{token}) -> not available ({e})\n"));
                alloc::vec![block(0, 0, &[], 1, true)]
            }
        });
    }
    let (Some(1), Some(id), Some(prop)) = (ty, id, get(7)) else {
        line(rep, alloc::format!("t={t_ms} ms: modem_svc: type {:?} id {:?}, payload {:?}, not answered\n", ty, id, top.iter().filter(|f| f.num >= 5).map(|f| f.num).collect::<Vec<_>>()));
        return None;
    };
    let op = pb_fields(prop.bytes)?;
    let mut inner = Vec::new();
    for f in op.iter() {
        let kv = pb_fields(f.bytes)?;
        let key = kv.iter().find(|x| x.num == 1).map(|x| x.bytes).unwrap_or(&[]);
        match f.num {
            3 => {
                let val = kv.iter().find(|x| x.num == 2).map(|x| x.bytes).unwrap_or(&[]);
                line(rep, alloc::format!("t={t_ms} ms: modem_svc property write {} = {} (token A#{token})\n", txt(key), txt(val)));
                match props.iter_mut().find(|(k, _)| k.as_slice() == key) {
                    Some(e) => e.1 = val.to_vec(),
                    None => props.push((key.to_vec(), val.to_vec())),
                }
                pb_put_bytes(&mut inner, 4, &[]);
            }
            1 => {
                let val = props.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v.clone()).unwrap_or_default();
                line(rep, alloc::format!("t={t_ms} ms: modem_svc property read {} -> \"{}\" (token A#{token})\n", txt(key), txt(&val)));
                let mut r = Vec::new();
                pb_put_bytes(&mut r, 1, &val);
                pb_put_bytes(&mut inner, 2, &r);
            }
            _ => {}
        }
    }
    if inner.is_empty() {
        return None;
    }
    let mut out = alloc::vec![0x08, 0x02, 0x15];
    out.extend_from_slice(&id.to_le_bytes());
    out.push(0x1D);
    out.extend_from_slice(&token.to_le_bytes());
    pb_put_bytes(&mut out, 7, &inner);
    Some(alloc::vec![out])
}

// ---------------------------------------------------------------------------
// The remote-file service on RAW channel 41 (`umts_rfs0`, Android's /vendor/bin/rfsd; decoded 2026-10-29 from rfsd's handlers and the Android capture's own channel-41 conversation). Each message: u16 cmd, u16 transaction, u32 body length, then the body as u32 words. The CP opens a file into a slot (OPEN 4: slot, path length, path; slots 1-2 are the NV files, 3 the protected NV, 4 up files by path), asks for I/O (IO_REQUEST 6: slot, offset, size, direction 1 read / 2 write), queries (OP_STATUS 7: slot) and closes (CLOSE 5: slot). The AP answers each with STATUS (3: status, slot; an open's also carries the file size): status 0 success, 1 an open that failed. The CP acks every STATUS with its own. A read streams DATA (1: slot, offset, size, bytes) chunks, each acked by the CP's cmd 1, then STATUS; a write is pulled by the AP, a cmd 2 {slot, offset, size} per chunk answered by the CP's cmd 2 {0, slot, size, bytes}, then STATUS. Chunks are G#7DC bytes, as rfsd's.
// ferros never writes the phone's NV or files: a write is pulled to the end and acknowledged, and its bytes are dropped (the CP keeps its NV in RAM; the next boot loads the NV on flash, as before). Opens are served only under the carrier-config root, read-only from the vendor_a logical partition; any other path fails its open.

const CH_RFS: u8 = 41;
const RFS_CHUNK: u32 = 0x7DC;

/// A transfer in progress: a write being pulled, or a read being streamed, chunk by chunk.
struct RfsXfer {
    tid: u16,
    slot: u32,
    off: u32,
    end: u32,
}

/// The remote-file service's state across messages: the transfers and the files open in slots (read whole at open; carrier-config files are a few KiB).
struct Rfs {
    pull: Option<RfsXfer>,
    read: Option<RfsXfer>,
    files: Vec<(u32, Vec<u8>)>,
}

fn rfs_status(link: &mut SitLink, tid: u16, status: u32, slot: u32, extra: u32) -> Result<(), alloc::string::String> {
    let mut m = alloc::vec![3u8, 0, tid as u8, (tid >> 8) as u8, 8, 0, 0, 0];
    for w in [status, slot, extra] {
        m.extend_from_slice(&w.to_le_bytes());
    }
    ring_send(link, true, CH_RFS, &m)
}

fn rfs_pull(link: &mut SitLink, p: &RfsXfer) -> Result<(), alloc::string::String> {
    let mut m = alloc::vec![2u8, 0, p.tid as u8, (p.tid >> 8) as u8, 0xC, 0, 0, 0];
    for w in [p.slot, p.off, (p.end - p.off).min(RFS_CHUNK)] {
        m.extend_from_slice(&w.to_le_bytes());
    }
    ring_send(link, true, CH_RFS, &m)
}

/// The next DATA chunk of a read: {1, tid, 12 + n, slot, offset, n, bytes}.
fn rfs_data(link: &mut SitLink, p: &RfsXfer, file: &[u8]) -> Result<(), alloc::string::String> {
    let n = (p.end - p.off).min(RFS_CHUNK);
    let mut m = alloc::vec![1u8, 0, p.tid as u8, (p.tid >> 8) as u8];
    m.extend_from_slice(&(12 + n).to_le_bytes());
    for w in [p.slot, p.off, n] {
        m.extend_from_slice(&w.to_le_bytes());
    }
    m.extend_from_slice(&file[p.off as usize..(p.off + n) as usize]);
    ring_send(link, true, CH_RFS, &m)
}

// The UE capability file service on the gipc channel (132), komodo's S5400: Pigweed RPC, where husky's S5300 asks the modem service on channel 130 (`modem_svc`).
// A packet is {1 type, 2 channel, 3 service (fixed32), 4 method (fixed32), 5 payload, 6 status, 7 call id}; a service's and a method's numbers are Pigweed's 65599 hash of their names.
// The names are read from Android's /vendor/bin/shared_modem_platform on komodo: `gems.uecap_file.UecapFileService` hashes to the service the CP names and `Read` to its method.
// Its handler there (uecap_file.cpp, read from the machine code): the file's bytes written to a server stream in blocks of the request's block size, each block a message {1 data}, then the call finished with a status, tried up to four times.
const GIPC_UECAP_FILE: u64 = 0xE62D_33E2;
const GIPC_READ: u64 = 0x5B78_66DA;
/// Pigweed RPC packet types: a stream's message from the server, and the response that ends a call.
const PW_SERVER_STREAM: u8 = 7;
const PW_RESPONSE: u8 = 1;
/// Pigweed's NOT_FOUND, the status of a read whose file is not there.
const PW_NOT_FOUND: u64 = 5;

/// A UE capability file from the vendor partition's /firmware/uecapconfig, where Android's service reads it ("[UECAP] Reading a file /vendor/firmware/uecapconfig/..." in komodo's own log), or why not.
fn uecap_vendor_file(name: &str) -> Result<Vec<u8>, alloc::string::String> {
    // The name is the CP's: only a plain file name is looked up.
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.') {
        return Err(alloc::format!("not a plain file name"));
    }
    let mut m = crate::partfs::mount("vendor")?;
    let ino = m.open(&alloc::format!("/firmware/uecapconfig/{name}"))?;
    if !ino.is_file() {
        return Err(alloc::format!("not a file"));
    }
    let mut v = alloc::vec![0u8; (ino.size as usize + 4095) & !4095];
    m.read(&ino, 0, &mut v)?;
    v.truncate(ino.size as usize);
    Ok(v)
}

/// One read of the UE capability file service answered: the request is {1 the most bytes the CP takes, 2 its block size, 3 a directory, 4 the file's name, 5 a band filter}.
/// The whole file goes, filter or not: Android on this device answered a request with a 30-byte filter with all 125955 bytes of the file ("Successfully sent125955 bytes").
fn gipc_file_read(rep: &mut Vec<u8>, t_ms: u64, link: &mut SitLink, call: u64, req: &[u8]) {
    let Some(rf) = pb_fields(req) else {
        line(rep, alloc::format!("t={t_ms} ms: gipc file read: a request that does not read, not answered\n"));
        return;
    };
    let g = |n: u32| rf.iter().find(|f| f.num == n);
    let name = alloc::string::String::from_utf8_lossy(g(4).map(|f| f.bytes).unwrap_or(&[])).into_owned();
    let packet = |ty: u8, data: Option<&[u8]>, status: u64| {
        let mut r = alloc::vec![0x08, ty, 0x10, 0x84, 0x01, 0x1D];
        r.extend_from_slice(&(GIPC_UECAP_FILE as u32).to_le_bytes());
        r.push(0x25);
        r.extend_from_slice(&(GIPC_READ as u32).to_le_bytes());
        if let Some(d) = data {
            let mut msg = Vec::new();
            pb_put_bytes(&mut msg, 1, d);
            pb_put_bytes(&mut r, 5, &msg);
        }
        if status != 0 {
            r.push(0x30);
            pb_put_varint(&mut r, status);
        }
        r.push(0x38);
        pb_put_varint(&mut r, call);
        r
    };
    // The FMT ring is 4 KiB and a block is most of it: each packet waits for the CP to drain the ring, up to 200 ms, as the modem service's replies do.
    let mut send = |link: &mut SitLink, p: &[u8]| {
        let t1 = now();
        let mut r = fmt_send(link, 132, p);
        while r.is_err() && since_us(t1) < 200_000 {
            nap();
            r = fmt_send(link, 132, p);
        }
        r
    };
    let file = uecap_vendor_file(&name);
    let (sent, end) = match &file {
        Ok(v) => {
            // WHY the filter: the block size is the CP's input and divides the file; zero would never end and a size past 32 KiB is no block of this ring, so such a request gets the 4000 this firmware asks for.
            let bsz = g(2).map(|f| f.val as usize).filter(|&n| (1..=1 << 15).contains(&n)).unwrap_or(4000);
            // WHY the min: the CP names the most it takes (field 1), and Android's handler sends that much of a longer file and no more.
            let most = g(1).map(|f| f.val as usize).unwrap_or(v.len()).min(v.len());
            let mut sent = 0;
            let mut end = Ok(());
            for b in v[..most].chunks(bsz) {
                end = send(link, &packet(PW_SERVER_STREAM, Some(b), 0));
                if end.is_err() {
                    break;
                }
                sent += b.len();
            }
            (sent, end.and_then(|()| send(link, &packet(PW_RESPONSE, None, 0))))
        }
        Err(_) => (0, send(link, &packet(PW_RESPONSE, None, PW_NOT_FOUND))),
    };
    let what = match (&file, &end) {
        (Ok(v), Ok(())) => alloc::format!("A#{sent} of A#{} bytes sent and the call ended", v.len()),
        (Ok(v), Err(e)) => alloc::format!("A#{sent} of A#{} bytes sent, then {e}", v.len()),
        (Err(e), Ok(())) => alloc::format!("not found told ({e})"),
        (Err(e), Err(s)) => alloc::format!("{e}; not found not sent: {s}"),
    };
    line(rep, alloc::format!("t={t_ms} ms: gipc file read {name} (call A#{call}): {what}\n"));
}

/// A carrier-config file from the vendor partition, or why not. Paths are the CP's: only plain names under the root, no "..", are looked up.
fn rfs_vendor_file(path: &str) -> Result<Vec<u8>, alloc::string::String> {
    let rel = path.strip_prefix(CARRIER_CONFIG_ROOT).filter(|r| r.starts_with('/') && !r.contains("..") && r.bytes().all(|c| c.is_ascii_graphic())).ok_or_else(|| alloc::string::String::from("outside the carrier-config root"))?;
    let mut m = crate::partfs::mount("vendor")?;
    let ino = m.open(&alloc::format!("/firmware/carrierconfig{rel}"))?;
    // A file over 4 MiB is not a carrier-config file; the CP's sizes are u32 anyway.
    if !ino.is_file() || ino.size > 1 << 22 {
        return Err(alloc::format!("not a file of a sane size"));
    }
    let mut v = alloc::vec![0u8; (ino.size as usize + 4095) & !4095];
    m.read(&ino, 0, &mut v)?;
    v.truncate(ino.size as usize);
    Ok(v)
}

/// One remote-file message from the CP: answered as rfsd answers it, writes pulled and dropped, carrier-config files read from the vendor partition.
fn rfs(rep: &mut Vec<u8>, t_ms: u64, b: &[u8], link: &mut SitLink, st: &mut Rfs) {
    // The CP's bytes: every word read is checked to lie inside the message.
    let w = |i: usize| if b.len() >= i + 4 { Some(u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])) } else { None };
    let (Some(head), Some(_len)) = (w(0), w(4)) else {
        return line(rep, alloc::format!("t={t_ms} ms: rfs: short message (A#{} bytes)\n", b.len()));
    };
    let (cmd, tid) = (head as u16, (head >> 16) as u16);
    let r = match (cmd, w(8)) {
        (3, _) => Ok(()),
        (7, Some(slot)) => {
            line(rep, alloc::format!("t={t_ms} ms: rfs OP_STATUS slot A#{slot} (tid A#{tid}) -> status 0\n"));
            rfs_status(link, tid, 0, slot, 0)
        }
        (5, Some(slot)) => {
            st.files.retain(|(s, _)| *s != slot);
            line(rep, alloc::format!("t={t_ms} ms: rfs CLOSE slot A#{slot} (tid A#{tid}) -> status 0\n"));
            rfs_status(link, tid, 0, slot, 0)
        }
        (4, Some(slot)) => {
            let n = w(12).unwrap_or(0) as usize;
            let path = if b.len() >= 16 + n { alloc::string::String::from_utf8_lossy(&b[16..16 + n]).trim_end_matches('\0').into() } else { alloc::string::String::from("?") };
            match rfs_vendor_file(&path) {
                Ok(v) => {
                    line(rep, alloc::format!("t={t_ms} ms: rfs OPEN slot A#{slot} {path} (tid A#{tid}) -> A#{} bytes\n", v.len()));
                    let size = v.len() as u32;
                    st.files.retain(|(s, _)| *s != slot);
                    st.files.push((slot, v));
                    rfs_status(link, tid, 0, slot, size)
                }
                Err(e) => {
                    line(rep, alloc::format!("t={t_ms} ms: rfs OPEN slot A#{slot} {path} (tid A#{tid}) -> status 1 ({e})\n"));
                    rfs_status(link, tid, 1, slot, 0)
                }
            }
        }
        (6, Some(slot)) => match (w(12), w(16), w(20)) {
            (Some(off), Some(size), Some(2)) => {
                line(rep, alloc::format!("t={t_ms} ms: rfs write slot A#{slot} G#{size:X} bytes at G#{off:X} (tid A#{tid}): pulled, not stored\n"));
                // Offset and size are the CP's: wrapping keeps a hostile pair from panicking the kernel; the pull then simply ends early.
                let p = RfsXfer { tid, slot, off, end: off.wrapping_add(size) };
                let r = if size == 0 { rfs_status(link, tid, 0, slot, 0) } else { rfs_pull(link, &p) };
                if size != 0 {
                    st.pull = Some(p);
                }
                r
            }
            (Some(off), Some(size), Some(1)) => match st.files.iter().find(|(s, _)| *s == slot) {
                Some((_, f)) => {
                    // The read is cut at the file's end: the CP asks for what it was told the size is, but its numbers are not trusted to index the file.
                    let end = (off as u64 + size as u64).min(f.len() as u64) as u32;
                    line(rep, alloc::format!("t={t_ms} ms: rfs read slot A#{slot} G#{size:X} bytes at G#{off:X} (tid A#{tid})\n"));
                    let p = RfsXfer { tid, slot, off: off.min(end), end };
                    let r = if p.off == p.end { rfs_status(link, tid, 0, slot, 0) } else { rfs_data(link, &p, f) };
                    if p.off != p.end {
                        st.read = Some(p);
                    }
                    r
                }
                None => {
                    line(rep, alloc::format!("t={t_ms} ms: rfs read slot A#{slot} (tid A#{tid}): no file open there -> status 1\n"));
                    rfs_status(link, tid, 1, slot, 0)
                }
            },
            (off, size, dir) => {
                line(rep, alloc::format!("t={t_ms} ms: rfs IO_REQUEST slot A#{slot} offset {off:?} size {size:?} direction {dir:?} (tid A#{tid}): not handled\n"));
                Ok(())
            }
        },
        // The CP's ack of a DATA chunk: the next one, or the read's STATUS.
        (1, _) => match st.read.as_mut() {
            Some(p) if p.tid == tid => {
                p.off += (p.end - p.off).min(RFS_CHUNK);
                if p.off >= p.end {
                    let (tid, slot) = (p.tid, p.slot);
                    st.read = None;
                    rfs_status(link, tid, 0, slot, 0)
                } else {
                    let slot = p.slot;
                    match st.files.iter().find(|(s, _)| *s == slot) {
                        Some((_, f)) => rfs_data(link, p, f),
                        None => Ok(()),
                    }
                }
            }
            _ => Ok(()),
        },
        (2, _) => match (st.pull.as_mut(), w(16)) {
            (Some(p), Some(n)) if p.tid == tid => {
                p.off = p.off.wrapping_add(n);
                if n == 0 || p.off >= p.end {
                    let (tid, slot) = (p.tid, p.slot);
                    st.pull = None;
                    line(rep, alloc::format!("t={t_ms} ms: rfs write slot A#{slot} pulled to the end -> status 0\n"));
                    rfs_status(link, tid, 0, slot, 0)
                } else {
                    rfs_pull(link, p)
                }
            }
            _ => {
                line(rep, alloc::format!("t={t_ms} ms: rfs data (tid A#{tid}) with no write pending, dropped\n"));
                Ok(())
            }
        },
        _ => {
            line(rep, alloc::format!("t={t_ms} ms: rfs cmd A#{cmd} (tid A#{tid}): not handled\n"));
            Ok(())
        }
    };
    if let Err(e) = r {
        line(rep, alloc::format!("  rfs reply not sent: {e}\n"));
    }
}

// ---------------------------------------------------------------------------
// Online: what the AP does for an online CP, one pass at a time. The diag stages (probe 1..=8) run passes for 90 s and log nearly everything; the service (`up`, probe SERVICE) keeps running them from the kernel's service loop (`service_poll`) for as long as the modem is up, logs only what matters, and queues the data call's DL packets for the `rmnet` object (`rmnet_call`).

/// The service's probe level: everything stage G#12 does except its tests (the router solicitation, the echo request, the queue reports), quiet, its DL packets queued for `rmnet`.
const SERVICE: u8 = 9;
/// How long after INIT_END the link's shared words are watched (`Online::early_watch`), and at most how many lines that logs.
const EARLY_US: u64 = 1 << 24;
const EARLY_LINES: u32 = 1 << 6;
/// How far the radio's setup has come (`Online::ril_step`), each step sent on the answer to the one before: the opening question out (or about to go), the radios on, the data stack's carrier manifest answered, the SIM's applications enabled, the data profiles sent, the allowed networks sent, done.
const RIL_ASKED: u8 = 0;
const RIL_POWERED: u8 = 1;
const RIL_MANIFEST: u8 = 2;
const RIL_UICC: u8 = 3;
const RIL_PROFILES: u8 = 4;
const RIL_ALLOWED: u8 = 5;
const RIL_DONE: u8 = 6;
/// DL packets the service holds for `rmnet` before the oldest gives way: a burst the IP process has not read yet (an IP stack drops on overflow anyway; TCP retransmits).
const DL_QUEUE: usize = 1 << 8;

/// The data call, as its reply gave it (SIT_SETUP_DATA_CALL, offsets into the whole message): G#E the call id, G#10 the PDP type, G#11 the IPv4 address, G#15 the IPv6 address, then two DNS entries of {IPv4, IPv6} at G#26 and G#3A, the MTU (u16) at G#8B. The addresses are the line's: kept for the IP process, never logged.
#[derive(Clone, Copy)]
struct Call {
    t_up: u64,
    cid: u8,
    pdp: u8,
    v4: [u8; 4],
    v6: [u8; 16],
    dns4: [u8; 4],
    dns6: [u8; 16],
    mtu: u16,
}

struct Online {
    t0: u64,
    probe: u8,
    done: [u32; PP_QUEUES as usize],
    link: SitLink,
    /// The CP has sent its first frame since INIT_END (`cp_spoke`): until then nothing is sent to it.
    probed: bool,
    powered: bool,
    next_reg: u64,
    /// The radio's setup, each step sent on the answer to the one before (`ril_step`): how far it has come (`RIL_*`) and the answer that moves it on (channel, message id, token).
    ril: u8,
    ril_next: Option<(u8, u16, u32)>,
    /// The data stack's carrier manifest: the token of the one sent last, until it is answered, and whether one has been (the setup's step after the radios).
    manifest: Option<u32>,
    manifest_in: bool,
    /// The data stack's line, chosen when the CP names its SIM (G#4602, `ril_frame`).
    line_cfg: Option<&'static Line>,
    /// The other stack's line (channel 245: the chip's other port), its manifest's token while unanswered, how far its own setup has come (`other_step`, the RIL_ steps from the manifest on) and the answer that setup waits for (id, token).
    line_other: Option<&'static Line>,
    manifest_other: Option<u32>,
    ril_other: u8,
    ril_other_next: Option<(u16, u32)>,
    reg_last: [Option<[u8; 4]>; 2],
    /// What each stack's data registration last said of 5G: its channel (EARFCN), then the three flags (EN-DC available, DCNR restricted, NR available), for the change line.
    nr_last: [Option<(u32, [u8; 3])>; 2],
    /// The last IND_SIGNAL_STRENGTH's parameters (G#0906, no identity, up to 256 bytes) and their length: logged whole at each change, past the frame cap, to be decoded against Android's readings of the same moment.
    sig_last: [u8; 256],
    sig_len: u32,
    /// The counter when the indication was last logged (0: never): once a 16 s at most (it changes every second or so and drowned the console).
    sig_logged: u64,
    /// When the signal is next asked for (µs since online): every 2 s while the data stack is registered and the screen is on, since on NR the CP sends no G#0906 of its own. Not while the screen is off: nobody reads it, and each ask brings the link back up and wakes the CP (2026-11-10: the modem's supplies drew ~540 mW with the screen off, against Android's ~40).
    sig_ask: u64,
    /// The screen state last told the CP (0 not yet, 1 on, 2 off), the preference read every pass (a memory read; its change wakes the service loop).
    screen_sent: u8,
    camp_seen: [u8; 2],
    /// The last MCC handed to the clock from IND_MCC, so the same country is said once.
    mcc_said: u16,
    call_sent: bool,
    /// Not before this (µs since online): the next setup after a refusal or a lost call.
    call_retry: u64,
    call: Option<Call>,
    rs_sent: bool,
    pp_reports: u32,
    props: Vec<(Vec<u8>, Vec<u8>)>,
    rfs_st: Rfs,
    frames: u32,
    packets: u32,
    changes: u32,
    per_ch: [u32; 256],
    /// Each stack's SIM status as the CP last answered it (G#200): the card state and how many applications it has. Nothing of the card's identity.
    sim: [Option<(u8, u8)>; 2],
    /// Per stack: the last RIL frame was one of a message in several frames with more to come, so the next frame on that channel is the message's next piece and carries no RIL header.
    ril_more: [bool; 2],
    last: (u32, u32, bool),
    dl: alloc::collections::VecDeque<Vec<u8>>,
    dl_dropped: u32,
    dl_bad: u32,
    /// `rmnet` SENDs: taken by the UL queue, refused as full.
    ul_sent: u32,
    ul_full: u32,
    /// DL packets still to log by shape (`probe` sets it).
    dl_log: u32,
    /// The link's shared words as last logged in the first `EARLY_US` after INIT_END (`early_watch`), and the lines left to log there.
    early_last: [u32; 10],
    early_left: u32,
    /// CP2AP_WAKEUP as last seen: a rise is the CP asking for the link, answered with the link acknowledgement.
    cp_wake: bool,
    /// Link acknowledgements sent (STATE).
    link_acks: u32,
    /// Since when the CP's wakeup line has been low (None while it is high, or once the link is down).
    idle_since: Option<u64>,
    /// Link suspends (STATE).
    suspends: u32,
    /// When the link was last suspended and last resumed, in counter ticks (None: not yet), for the line at a CP's crash.
    suspended_at: Option<u64>,
    resumed_at: Option<u64>,
    /// UL packets still to log by shape (TRACE sets both).
    ul_log: u32,
    /// The control block (docs/RADIO-CONTROLS.md), looked at every pass: its generation when last looked at (None: not yet), the re-register count last acted on (None: not yet seen, the first look only records it), and when the radio goes back on after a re-register's off.
    ctl_gen: Option<u64>,
    rereg_seen: Option<u64>,
    rereg_on: Option<u64>,
    /// The tracks last published (µs since online), and the call the detail was last published for (None: never; Some(None): no call).
    tracks_at: u64,
    detail_for: Option<Option<u8>>,
    /// The data stack's serving cell from its last registration reply, and when it came (µs since online): docs/LOCATION.md. Location data: served on `cell` only, never logged.
    serving: Option<Serving>,
    serving_at: u64,
    /// The data stack's network from SIT_GET_OPERATOR (MCC, MNC, the MNC's digits): asked as the stack registers.
    plmn: Option<(u16, u16, u8)>,
}

/// The serving cell as SIT_GET_PS_REG_STATE's reply gives it, by the vendor's own reader (vendor.radio.protocol.sit.stream.so, ProtocolNetDataRegStateAdapter's accessors, read 2026-11-11), offsets into the parameters after the 12-byte response header, little-endian, unaligned:
/// 0 state, 1 reject cause, 2 the most data calls at once, 3 the radio technology (the CP's code), 4 LAC u16, 8 cell id u32 (GSM, UMTS), 12 PSC u8, 13 TAC u32, 17 PCI u32, 21 ECI u32, 25 CSG id u32, 29 timing advance u32, 33 IMS voice over PS, 34 emergency service; with 39 bytes or more 35 the channel (EARFCN) u32; with 42 or more 39 EN-DC available, 40 DCNR restricted, 41 NR available; with 62 or more 42 the NR cell (NCI) u64, and when the technology byte is 21 (G#15) the NR PCI at 50, TAC at 54 and NR-ARFCN at 58, which the reader then returns in place of 17, 13 and 35.
/// Absent fields are all ones (the reader's own "unknown" for the ECI, CSG and timing advance), and the NCI 0.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Serving {
    state: u8,
    rat: u8,
    lac: u16,
    cid: u32,
    tac: u32,
    eci: u32,
    pci: u32,
    earfcn: u32,
    ta: u32,
    nci: u64,
    nr_tac: u32,
    nr_pci: u32,
    nr_arfcn: u32,
}

/// The vendor reader's technology byte for NR (its NR fields are taken only at this value).
const SIT_RAT_NR: u8 = 21;

impl Serving {
    fn parse(p: &[u8]) -> Option<Serving> {
        // The parameters are the CP's: each group is read only when the reply is long enough to hold it (the reader's own length tests, 39, 42 and 62), and a reply too short for the base fields (to the timing advance's end, 33) is no cell. Without these a short reply from the CP would index past the parameters and panic the driver (and the data call with it).
        let n = p.len();
        if n < 33 {
            return None;
        }
        let u32_at = |o: usize| u32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]]);
        let mut s = Serving {
            state: p[0],
            rat: p[3],
            lac: u16::from_le_bytes([p[4], p[5]]),
            cid: u32_at(8),
            tac: u32_at(13),
            eci: u32_at(21),
            pci: u32_at(17),
            earfcn: !0,
            ta: u32_at(29),
            nci: 0,
            nr_tac: !0,
            nr_pci: !0,
            nr_arfcn: !0,
        };
        if n >= 39 {
            s.earfcn = u32_at(35);
        }
        if n >= 62 {
            s.nci = u64::from_le_bytes([p[42], p[43], p[44], p[45], p[46], p[47], p[48], p[49]]);
            if s.rat == SIT_RAT_NR {
                s.nr_pci = u32_at(50);
                s.nr_tac = u32_at(54);
                s.nr_arfcn = u32_at(58);
            }
        }
        Some(s)
    }
}

/// `cell`'s reply (docs/LOCATION.md), little-endian, 62 bytes: 0 valid u8 (0: no serving cell known), 1 the change count u32, 5 its age in ms u32, 9 the registration state u8, 10 the technology u8 (the CP's code), 11 MCC u16, 13 MNC u16, 15 the MNC's digits u8 (0 not known), 16 LAC u16, 18 cell id u32, 22 TAC u32, 26 ECI u32, 30 PCI u32, 34 EARFCN u32, 38 timing advance u32, 42 NCI u64, 50 NR TAC u32, 54 NR PCI u32, 58 NR-ARFCN u32. Unknown values all ones (NCI 0).
pub const CELL_LEN: usize = 62;

/// The serving cell's change count, under the lock: it moves at every change of the cell, the network, or the service (a service that ends has no cell).
static mut CELL_GEN: u32 = 0;
/// The WATCH calls held on `cell`, under the lock: each its reply token and the count its caller last saw. Four at most (the place service is the one reader meant).
static mut CELL_WATCHES: [Option<([u8; 32], u32)>; 1 << 2] = [None; 1 << 2];

/// The reply as it stands, under the lock, from the service (None: not running, no cell).
fn cell_reply(o: Option<&Online>) -> [u8; CELL_LEN] {
    let mut r = [0u8; CELL_LEN];
    let count = unsafe { *(&raw const CELL_GEN) };
    r[1..5].copy_from_slice(&count.to_le_bytes());
    let Some((o, s)) = o.and_then(|o| o.serving.map(|s| (o, s))) else { return r };
    r[0] = 1;
    r[5..9].copy_from_slice(&((since_us(o.t0).wrapping_sub(o.serving_at) / 1000) as u32).to_le_bytes());
    r[9] = s.state;
    r[10] = s.rat;
    let (mcc, mnc, digits) = o.plmn.unwrap_or((!0, !0, 0));
    r[11..13].copy_from_slice(&mcc.to_le_bytes());
    r[13..15].copy_from_slice(&mnc.to_le_bytes());
    r[15] = digits;
    r[16..18].copy_from_slice(&s.lac.to_le_bytes());
    for (at, v) in [(18, s.cid), (22, s.tac), (26, s.eci), (30, s.pci), (34, s.earfcn), (38, s.ta)] {
        r[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    r[42..50].copy_from_slice(&s.nci.to_le_bytes());
    for (at, v) in [(50, s.nr_tac), (54, s.nr_pci), (58, s.nr_arfcn)] {
        r[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    r
}

/// The serving cell changed (or the service ended: None), under the lock: the count moves and every held WATCH is answered with the reply as it now stands. The service passes itself (it is ONLINE's content, borrowed mutably where it calls this).
fn cell_changed(o: Option<&Online>) {
    unsafe { *(&raw mut CELL_GEN) = (*(&raw const CELL_GEN)).wrapping_add(1) };
    let r = cell_reply(o);
    for w in unsafe { (*(&raw mut CELL_WATCHES)).iter_mut() } {
        if let Some((t, _)) = w.take() {
            ferros_sys::reply(&t, &r);
        }
    }
}

/// A call on `cell` (main.rs `cell_thread`): `[0]` GET → the reply now; `[1, count u32]` WATCH → the reply at once when the count differs from the caller's, else held until the serving cell next changes (a fifth WATCH while four are held answers the oldest as it stands, which asks again). Returns the reply to send now, or None when the call is held.
pub fn cell_call(req: &[u8], token: &[u8; 32]) -> Option<[u8; CELL_LEN]> {
    crate::hw::locked(|| {
        let now = cell_reply(unsafe { (*(&raw const ONLINE)).as_ref() });
        match req {
            [1, a, b, c, d, ..] => {
                let seen = u32::from_le_bytes([*a, *b, *c, *d]);
                if seen != unsafe { *(&raw const CELL_GEN) } {
                    return Some(now);
                }
                let ws = unsafe { &mut *(&raw mut CELL_WATCHES) };
                if ws.iter().all(|w| w.is_some()) {
                    if let Some((t, _)) = ws[0].take() {
                        ferros_sys::reply(&t, &now);
                    }
                    ws.rotate_left(1);
                }
                if let Some(w) = ws.iter_mut().find(|w| w.is_none()) {
                    *w = Some((*token, seen));
                }
                None
            }
            _ => Some(now),
        }
    })
}

/// Bytes as hex, `n` of them from `at`.
fn hexs(at: &dyn Fn(u32) -> u8, n: u32) -> alloc::string::String {
    let mut h = alloc::string::String::new();
    for i in 0..n {
        h.push_str(&alloc::format!("{:02X}", at(i)));
    }
    h
}

/// The LTE signal in IND_SIGNAL_STRENGTH (G#0906), as read 2026-11-03: two bytes, then 32-bit words, and at word 15 Android's LteSignalStrength in its order (radio HAL: signal strength in ASU, RSRP and RSRQ as positive dB, RS-SNR in tenths of a dB, CQI, timing advance), measured (20, 89, 7, 190, 2, 12) on a registered NSA link, the NR words after it zero. The layout is inferred from those ranges and their moving together, not yet checked against Android's readings of the same moment; each field is taken only inside the HAL's own range for it (outside it, nothing is shown).
struct LteSignal {
    rssi: Option<i64>,
    rsrp: Option<i64>,
    rsrq: Option<i64>,
    /// Tenths of a dB.
    snr: Option<i64>,
}
fn lte_signal(p: &[u8]) -> LteSignal {
    let word = |k: usize| -> Option<i64> {
        let o = 2 + 4 * k;
        (o + 4 <= p.len()).then(|| i32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]]) as i64)
    };
    LteSignal {
        // ASU 0-31 (99 unknown): RSSI = -113 + 2 ASU dBm.
        rssi: word(15).filter(|v| (0..=31).contains(v)).map(|v| -113 + 2 * v),
        rsrp: word(16).filter(|v| (44..=140).contains(v)).map(|v| -v),
        rsrq: word(17).filter(|v| (3..=20).contains(v)).map(|v| -v),
        snr: word(18).filter(|v| (-200..=300).contains(v)),
    }
}

impl Online {
    /// The corners' cellular circle (ferros_sys::measure): what the driver knows of the link, each measure in its unit, and the LTE signal from IND_SIGNAL_STRENGTH (`lte_signal`). State: connected with a data call up, on while the data stack is registered (1 home, 5 roaming) or searching; the technology the registration's fourth byte, the RIL radio technology (14 LTE, 20 NR, as ferros_sys's TECH_ codes).
    fn publish_status(&self) {
        use ferros_sys::{measure as k, measure_word as w, status, MEASURE_NONE};
        let reg = self.reg_last[1];
        status(0, w(k::STATE, if self.call.is_some() { 2 } else { 1 }));
        status(1, match reg {
            Some([1 | 5, _, _, rat]) => w(k::TECH, rat as i64),
            _ => MEASURE_NONE,
        });
        let s = lte_signal(&self.sig_last[..self.sig_len as usize]);
        status(2, s.rssi.map_or(MEASURE_NONE, |v| w(k::RSSI, v * 1000)));
        status(3, s.rsrp.map_or(MEASURE_NONE, |v| w(k::RSRP, v * 1000)));
        status(4, s.rsrq.map_or(MEASURE_NONE, |v| w(k::RSRQ, v * 1000)));
        status(5, s.snr.map_or(MEASURE_NONE, |v| w(k::SNR, v * 100)));
    }
    /// The service's next timed action in counter ticks, 0 for none (`next_deadline`): each the time its own check in `step` or `service_extras` waits for, so the wait ends when that check would act.
    fn next_deadline(&self) -> u64 {
        let f = crate::hw::freq();
        // µs since online as counter ticks, one tick late so the check's `>` holds when the wait ends.
        let at = |us: u64| self.t0 + us * f / 1_000_000 + 1;
        let home = matches!(self.reg_last[1], Some([1 | 5, ..]));
        let dark = ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1;
        let mut t = u64::MAX;
        // WHY the mins: the earliest of the deadlines, not a bound on anyone's value.
        if let (Some(t1), false, true) = (self.idle_since, LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed), self.probe == SERVICE && link_suspends()) {
            // Only while the 30 ms are still ahead. Once they have passed, what holds the link up is a ring the CP has not emptied or its wakeup line, and neither changes by the clock: offered as a deadline then, it ended every wait at once.
            // Measured on the Pro, 2026-12-16: A#1478365 passes and as many waits in 64 s with "deadlines due now G#01", the command ring at head 1352 tail 1376 for hours, the A715s busy A#238/256 and the chip at A#72 C with the screen off.
            // The step looks again at every pass an interrupt or a call brings (`service_poll`).
            let d = t1 + 30_000 * f / 1_000_000 + 1;
            if d > ferros_sys::now() {
                t = t.min(d);
            }
        }
        if self.probe >= 3 {
            t = t.min(at(self.next_reg));
        }
        if self.probe >= 8 && !self.call_sent && home {
            t = t.min(at(self.call_retry));
        }
        if self.probe >= 3 && self.screen_sent == 1 && home {
            t = t.min(at(self.sig_ask));
        }
        if let Some(r) = self.rereg_on {
            t = t.min(at(r));
        }
        if self.probe == SERVICE && !dark {
            t = t.min(at(self.tracks_at + 2_000_000));
        }
        if t == u64::MAX { 0 } else { t }
    }

    /// Which of `next_deadline`'s sources are due by `now` (2026-11-27, measuring the Pro's loop: A#61000 passes and as many waits a second, so the wait returns at once): bit 0 the link down after the wakeup line fell, 1 the registration ask, 2 the call's retry, 3 the signal ask, 4 the re-registration, 5 the tracks.
    fn deadlines_due(&self, now: u64) -> u32 {
        let f = crate::hw::freq();
        let at = |us: u64| self.t0 + us * f / 1_000_000 + 1;
        let home = matches!(self.reg_last[1], Some([1 | 5, ..]));
        let dark = ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1;
        let mut due = 0;
        if let (Some(t1), false, true) = (self.idle_since, LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed), self.probe == SERVICE && link_suspends()) {
            due |= ((t1 + 30_000 * f / 1_000_000 + 1 <= now) as u32) << 0;
        }
        if self.probe >= 3 {
            due |= ((at(self.next_reg) <= now) as u32) << 1;
        }
        if self.probe >= 8 && !self.call_sent && home {
            due |= ((at(self.call_retry) <= now) as u32) << 2;
        }
        if self.probe >= 3 && self.screen_sent == 1 && home {
            due |= ((at(self.sig_ask) <= now) as u32) << 3;
        }
        if let Some(r) = self.rereg_on {
            due |= ((at(r) <= now) as u32) << 4;
        }
        if self.probe == SERVICE && !dark {
            due |= ((at(self.tracks_at + 2_000_000) <= now) as u32) << 5;
        }
        due
    }

    /// The service's own part of a pass (docs/RADIO-CONTROLS.md): the tracks every two seconds while the screen is on (none in the dark: nobody sees them), the detail when the call comes or goes, and the control block at every pass (a knob set wakes the service loop, kernel SYS_CONTROL; until 2026-11-13 it was looked at four times a second).
    #[inline(never)]
    fn service_extras(&mut self, rep: &mut Vec<u8>) {
        let t = since_us(self.t0);
        if ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) != 1 && t.wrapping_sub(self.tracks_at) >= 2_000_000 {
            self.tracks_at = t;
            self.publish_tracks();
        }
        let call = self.call.map(|c| c.cid);
        if self.detail_for != Some(call) {
            self.detail_for = Some(call);
            self.publish_detail();
        }
        {
            let c = ferros_sys::controls(ferros_sys::control::CELLULAR);
            if self.ctl_gen != Some(c[0]) {
                self.ctl_gen = Some(c[0]);
                let n = c[ferros_sys::control::CELL_REREGISTER as usize];
                // The first look only records the count: a count set before this service came up is not an order to this one.
                if self.rereg_seen.is_some_and(|s| s != n) && self.rereg_on.is_none() {
                    match sit_request(&mut self.link, CH_FMT0 + 1, SIT_SET_RADIO_POWER, &[1, 0, 0, 0, 0, 0]) {
                        Ok(tok) => line(rep, alloc::format!("t={} ms: re-register asked: -> SIT_SET_RADIO_POWER off ch A#{} token A#{tok}\n", t / 1000, CH_FMT0 + 1)),
                        Err(e) => line(rep, alloc::format!("t={} ms: re-register: SIT_SET_RADIO_POWER off not sent: {e}\n", t / 1000)),
                    }
                    // Back on half a second later, as the bring-up's own cycle (stage G#10).
                    self.rereg_on = Some(t + 500_000);
                }
                self.rereg_seen = Some(n);
            }
        }
        if self.rereg_on.is_some_and(|at| t > at) {
            self.rereg_on = None;
            match sit_request(&mut self.link, CH_FMT0 + 1, SIT_SET_RADIO_POWER, &[2, 0, 0, 0, 0, 0]) {
                Ok(tok) => line(rep, alloc::format!("t={} ms: re-register: -> SIT_SET_RADIO_POWER on ch A#{} token A#{tok}\n", t / 1000, CH_FMT0 + 1)),
                Err(e) => line(rep, alloc::format!("t={} ms: re-register: SIT_SET_RADIO_POWER on not sent: {e}\n", t / 1000)),
            }
            // The registration asked again in a second, not at the 64 s backstop.
            self.next_reg = t + 1_000_000;
        }
    }

    /// The tracks (ferros_sys::measure), beyond the eight slots: the data stack's registration state (the reply's first byte), the call's MTU, packets down and up, dropped down (the queue full, or malformed), refused up (the ring full), and the link's suspends. Each emptied where unknown.
    fn publish_tracks(&self) {
        use ferros_sys::{measure as k, measure_word as w, status_track, MEASURE_NONE};
        status_track(0, self.reg_last[1].map_or(MEASURE_NONE, |s| w(k::REGISTRATION, s[0] as i64)));
        status_track(1, self.call.map_or(MEASURE_NONE, |c| w(k::MTU, c.mtu as i64)));
        status_track(2, w(k::PACKETS_DOWN, self.packets as i64));
        status_track(3, w(k::PACKETS_UP, self.ul_sent as i64));
        status_track(4, w(k::DROPPED_DOWN, (self.dl_dropped + self.dl_bad) as i64));
        status_track(5, w(k::DROPPED_UP, self.ul_full as i64));
        status_track(6, w(k::SUSPENDS, self.suspends as i64));
    }

    /// The detail for the settings page (ferros_detail::CELLULAR, behind the Settings capability): the line's carrier where the table names it, the data and attach APNs, and while a call is up its addresses and DNS servers (the line's: never logged, shown only to the person).
    fn publish_detail(&self) {
        use ferros_detail::vsf::VsfType;
        // The APNs are this driver's own ASCII constants.
        let text = |b: &[u8]| VsfType::a(ferros_detail::vsf::Ascii::checked("apn", b.iter().map(|&c| c as char).collect::<alloc::string::String>()));
        // Each row only where the line has it: no carrier's name for a line the table does not hold, no APN where none is known, the attach APN only where an attach message names one (Verizon's rides in its profile table).
        let mut f = alloc::vec![];
        if let Some(l) = self.line_cfg {
            if let Some(name) = l.carrier {
                f.push(("carrier", VsfType::a(ferros_detail::vsf::Ascii::lit(name))));
            }
            // The network the data stack is registered on, where the table names it (`network_name`).
            if let Some(name) = self.plmn.and_then(|(mcc, mnc, _)| network_name(mcc, mnc)) {
                f.push(("network", VsfType::a(ferros_detail::vsf::Ascii::lit(name))));
            }
            if let Some((apn, _)) = l.data {
                f.push(("apn", text(apn)));
            }
            if let Some(a) = &l.attach {
                f.push(("attach_apn", text(a.apn)));
            }
        }
        if let Some(c) = self.call {
            if c.v4 != [0; 4] {
                f.push(("ipv4", VsfType::ni(c.v4)));
                f.push(("dns4", VsfType::ni(c.dns4)));
            }
            if c.v6 != [0; 16] {
                f.push(("ipv6", VsfType::nj(c.v6)));
                f.push(("dns6", VsfType::nj(c.dns6)));
            }
        }
        ferros_detail::publish(ferros_sys::control::CELLULAR, f);
    }

    /// A RIL indication on channel `ch` (`at`: the frame's bytes, the RCM message from 12): the first physical-channel-config, NITZ and call-list indications (the stack camped on a cell) logged past the cap too, header only; NITZ every time, whole, and the zone from it; the network's MCC.
    #[inline(never)]
    fn ind_frame(&mut self, rep: &mut Vec<u8>, ch: u8, flen: u32, at: &dyn Fn(u32) -> u8) {
        let t0 = self.t0;
        let id = at(14) as u16 | (at(15) as u16) << 8;
        let k = (ch - CH_FMT0) as usize;
        let bit = match id { 0x0742 => 1u8, 0x0905 => 2, 0x0604 => 4, _ => 0 };
        if bit != 0 && self.camp_seen[k] & bit == 0 {
            self.camp_seen[k] |= bit;
            line(rep, alloc::format!("t={} ms: ch A#{ch} first indication G#{id:04X} {}\n", since_us(t0) / 1000, sit_name(id)));
        }
        // NITZ, every time, whole: the network's time, its zone and daylight-saving offset, for the clock (layout read from these dumps; SIT is closed).
        if id == 0x0905 {
            let mut l = alloc::string::String::new();
            for i in 12..flen.min(12 + 96) {
                let _ = core::fmt::Write::write_fmt(&mut l, format_args!("{:02X}", at(i)));
            }
            line(rep, alloc::format!("t={} ms: NITZ ({flen} bytes) {l}\n", since_us(t0) / 1000));
            // The zone (kernel zone.rs; owner, 2026-11-10: "cellular, then GPS"), handed to the kernel on every NITZ. The parameters after the 8-byte indication header, as the vendor's ProtocolNitzData reads them (vendor.radio.protocol.sit.stream.so, its accessors need 17 bytes): 0 the daylight flag valid, 1-6 the time (UTC), 7 the zone in signed quarter hours (the whole legal offset, daylight time in it), 8 the daylight adjustment in hours, 9 the weekday, 10 MM info, 11-16 the network (MCC then MNC, ASCII).
            if flen >= 20 + 17 {
                let p = |i: u32| at(20 + i);
                let offset = p(7) as i8 as i32 * 900;
                let dst = (p(0) != 0).then_some(p(8) != 0);
                let mcc = mcc_of([p(11), p(12), p(13)]);
                // The network's time to the clock as the carrier's reading (kernel rtc.rs `witness_held`; docs/TIME.md "Witnesses"): parameters 1-6, the year since 2000, month, day, hour, minute and second, UTC, binary (read from two dumps against the dev box's clock, 2026-12-13 and 2026-12-14).
                // WHY the bounds: the fields are the network's, over the air; a month of 0 or an hour of 31 is no date.
                let (y, mo, d, h, mi, sec) = (p(1) as i64, p(2) as u32, p(3) as u32, p(4) as u32, p(5) as u32, p(6) as u32);
                let clock = if (1..=12).contains(&mo) && (1..=31).contains(&d) && h < 24 && mi < 60 && sec < 60 {
                    // The network stamps whole seconds and the message takes its time to come: the reading is the second after the stamped one, within two seconds either side (1 << 1; NITZ states no accuracy, and a check's line says how far it lay from the other witnesses).
                    let ops = ferros_sys::EAGLE_OSCILLATIONS_PER_SECOND as i64;
                    let eagle = (ferros_tz::eagle_from_civil(2000 + y, mo, d, h, mi, sec) + 1) * ops;
                    if ferros_sys::zone::reading(eagle, (1 << 1) * ops as u64, ferros_sys::now(), 0) { ", its time to the clock's check" } else { ", its time REFUSED" }
                } else {
                    ", its time no date"
                };
                line(rep, alloc::format!("t={} ms: NITZ: time 20{y:02}-{mo:02}-{d:02} {h:02}:{mi:02}:{sec:02} UTC{clock}\n", since_us(t0) / 1000));
                let ok = ferros_sys::zone::network(mcc, Some((offset, dst)));
                line(rep, alloc::format!("t={} ms: NITZ: MCC A#{mcc}, UTC {}{} min{}, to the clock{}\n", since_us(t0) / 1000, if offset < 0 { "-" } else { "+" }, offset.unsigned_abs() / 60, match dst {
                    Some(true) => ", daylight time",
                    Some(false) => ", standard time",
                    None => "",
                }, if ok { "" } else { ": REFUSED" }));
            }
        }
        // The network's country alone (SIT IND_MCC, G#072D): its MCC as three ASCII digits after the header's first parameter byte (the vendor's ProtocolNetMccAdapter copies them from there), for the zone when NITZ has not come.
        if id == 0x072D && flen >= 20 + 4 {
            let mcc = mcc_of([at(21), at(22), at(23)]);
            if mcc != 0 && mcc != self.mcc_said {
                self.mcc_said = mcc;
                let ok = ferros_sys::zone::network(mcc, None);
                line(rep, alloc::format!("t={} ms: the network's MCC A#{mcc}, to the clock{}\n", since_us(t0) / 1000, if ok { "" } else { ": REFUSED" }));
            }
        }
    }

    /// The radio setup's opening question, SIT_GET_RADIO_POWER on the first stack's channel: its answer says the CP's RIL is taking requests, and turns the radios on (`ril_step`).
    #[inline(never)]
    fn ril_ask(&mut self, rep: &mut Vec<u8>) {
        let t = since_us(self.t0) / 1000;
        match sit_request(&mut self.link, CH_FMT0, SIT_GET_RADIO_POWER, &[]) {
            Ok(tok) => {
                self.ril_next = Some((CH_FMT0, SIT_GET_RADIO_POWER, tok));
                line(rep, alloc::format!("t={t} ms: -> SIT_GET_RADIO_POWER (G#{SIT_GET_RADIO_POWER:X}) token A#{tok} on ch A#{CH_FMT0}\n"));
            }
            Err(e) => line(rep, alloc::format!("t={t} ms: SIT_GET_RADIO_POWER not sent: {e}\n")),
        }
    }

    /// The CP's first frame after INIT_END, on any channel of either ring (its platform services up: the modem service's property write 1.2 to 1.6 s after INIT_END on every run on both devices): the radio's setup opens with its question.
    /// Nothing goes to the CP before it: the 8a's CP (2026-11-13) took a RIL request written within a millisecond of INIT_END as the end of it, consuming nothing from either TX ring after it, never moving cp2ap_msg off PHONE_START and sending nothing more, the modem service included (`early_watch`: fmt tx A#24/A#0 for 15 s); the same build with the question sent on this frame instead ran the whole setup by 1.8 s.
    #[inline(never)]
    fn cp_spoke(&mut self, rep: &mut Vec<u8>) {
        self.probed = true;
        self.ril_ask(rep);
    }

    /// A RIL message on channel `ch` (`h`: the first 12 bytes of its RCM message, zeros past its `len`; `iccid`: the ICCID a G#4602 carries, else empty): the CP's G#4602 indication (the SIM's identity for the carrier lookup) is answered with SIT_OEM_SET_CARRIER_CONFIG_MANIFEST on the same stack (stage G#10 on), the pack the line's own (`line_for`), and the answer the radio's setup waits for moves it on.
    /// G#4602 as husky's CP sends it (2026-12-27, A#207 bytes), offsets into the whole message: G#8 the rest's length (u32), G#C the ICCID as ASCII digits [21], G#21 the IMSI as ASCII digits, G#41 one byte (2 on the line measured, whose MNC has two digits; its meaning not checked), G#42 a name [16] and G#52 a name (both the provider's on the line measured).
    #[inline(never)]
    fn ril_frame(&mut self, rep: &mut Vec<u8>, ch: u8, len: u32, h: &[u8; 12], iccid: &[u8]) {
        let id = u16::from_le_bytes([h[2], h[3]]);
        if h[0] == 2 && id == 0x4602 && self.probe >= 6 {
            let t = since_us(self.t0) / 1000;
            // The line's settings by its ICCID's first digits (`line_for`); the data stack's are the ones the setup and the call use.
            let cfg = line_for(iccid);
            if ch == CH_FMT0 + 1 {
                self.line_cfg = Some(cfg);
            } else {
                self.line_other = Some(cfg);
            }
            // A pack the vendor image does not list stops the setup here, said by name: no other pack is tried in its place.
            match pack_manifest(cfg.pack).and_then(|id| sit_request(&mut self.link, ch, SIT_OEM_SET_CARRIER_CONFIG_MANIFEST, &carrier_manifest_params(&id)).map(|tok| (id, tok))) {
                Ok((id, tok)) => {
                    // The data stack's manifest is the one the setup waits for (the carrier pack in on the stack that registers); the other stack's is answered and moves nothing.
                    if ch == CH_FMT0 + 1 {
                        self.manifest = Some(tok);
                    } else {
                        self.manifest_other = Some(tok);
                    }
                    line(rep, alloc::format!("t={t} ms: -> SIT_OEM_SET_CARRIER_CONFIG_MANIFEST {} pack {} manifest {} ch A#{ch} token A#{tok}\n", CARRIER_CONFIG_ROOT, cfg.pack, id.iter().map(|b| alloc::format!("{b:02x}")).collect::<alloc::string::String>()));
                }
                Err(e) => line(rep, alloc::format!("t={t} ms: carrier manifest not sent for the pack {}: {e}\n", cfg.pack)),
            }
        }
        // A response: its token at 6 (its 12-byte header whole). The data stack's manifest answered moves the setup on once the radios are on (or as soon as they are, `ril_step`); any other answer only when it is the one awaited.
        if h[0] == 1 && len >= 12 {
            let tok = u32::from_le_bytes([h[6], h[7], h[8], h[9]]);
            if id == SIT_OEM_SET_CARRIER_CONFIG_MANIFEST && ch == CH_FMT0 + 1 && self.manifest == Some(tok) {
                self.manifest = None;
                self.manifest_in = true;
                // The first manifest moves the setup on from the radios' power-on; a later one (the CP names the SIM again: another profile enabled on the chip) runs the setup again from here, for the line now chosen.
                // Measured on husky, 2026-12-27: the second Hologram profile enabled under ferros brought a new G#4602 and its manifest, the call was lost, and with nothing more sent the data stack stayed unregistered (state 0) for the A#80 s watched.
                if matches!(self.ril, RIL_POWERED | RIL_DONE) && self.probe >= 6 {
                    self.ril = RIL_MANIFEST;
                    self.ril_step(rep);
                }
            } else if self.ril_next == Some((ch, id, tok)) {
                self.ril_next = None;
                self.ril_step(rep);
            } else if id == SIT_OEM_SET_CARRIER_CONFIG_MANIFEST && ch == CH_FMT0 && self.manifest_other == Some(tok) {
                // The other stack's manifest answered: its own setup starts (a later one, its SIM named again, starts it again).
                self.manifest_other = None;
                self.ril_other = RIL_MANIFEST;
                self.other_step(rep);
            } else if ch == CH_FMT0 && self.ril_other_next == Some((id, tok)) {
                self.ril_other_next = None;
                self.other_step(rep);
            }
        }
    }

    /// The radio's setup, each step on the answer the step before waits for, in the order the timers sent them until 2026-11-12 (radio on 3 s, UICC 6.2, profiles 6.5, allowed networks 6.8, data allowed 7 s after INIT_END), which the CP answered in milliseconds every time (stage logs: GET_RADIO_POWER in 2 ms, SET_RADIO_POWER in under 200, the manifest, UICC and allowed networks within 3). The CP's errors do not stop it: the two data profiles with id -1 get error 2 on Android as well.
    /// - The opening question answered: the radios on, both stacks, as each Android RIL instance powers its own (state 2 = on; the two option bytes are forEmergencyCall and preferredForEmergencyCall, NetworkService::DoRadioPower and ProtocolNetworkBuilder::BuildRadioPower: both 0, a plain power-on for data), and each stack's SIM status. The CP's G#4602 came right after the radio-on answer on every run, and the manifest's answer moves the setup on.
    /// - The manifest answered: the SIM's applications enabled (SIT_SET_UICC_SUBSCRIPTION 1: ProtocolSimBuilder::BuildSetUicc, what Android's enableUiccApplications(true) sends for each SIM at boot).
    /// - That answered: the line's data profiles, then its attach message where it has one (`Line`: Verizon's attach APN rides in the profile table, the IMS profile's types carrying IA; the Hologram line gets SIT_SET_INITIAL_ATTACH_APN after its profiles, as Android sends it).
    /// - The last of those answered: the allowed networks (SIT_SET_ALLOW_NETWORK, a u32 RAT bitmap in the CP's numbering: ProtocolNetworkBuilder::BuildSetAllowedNetworkTypeBitmap; the line's mask, for Verizon the one the CP itself reports, GET_ALLOW_NETWORK G#4_03FE). The data stack sits not searching until this one (Android's boot trace, 2026-10-29) and registered 1.2 s after it on the Pro (2026-11-12: 6801 to 7982 ms).
    /// - That answered: data on the data stack (the preferred data modem, one byte, the stack's index: ProtocolPsBuilder::BuildSetPreferredDataModem; SIT_SET_PS_SERVICE 1: ProtocolNetworkBuilder::BuildAllowData), and in the stage diagnostics the read-only queries (the stack's enabled state, the carrier-restriction policy, voice registration, network-selection mode, preferred network type, packet service, allowed networks), whose answers only a stage logs.
    /// Stages c to f stop short of the manifest: there the data stack's radio-on answer sends stage f's initial-attach APN and stage e's data requests.
    /// No radio cycle: until 2026-11-12 the data stack's radio went off and on again 9 and 9.5 s after INIT_END, on the theory that its first power-on predated the carrier pack. The Pro's run that day registered (01 00 00 14 at 7982 ms) and had its data call up (8623 ms) before the cycle, which then threw both away: registration 00 00 00 14, then 00 00 00 0E, the call lost, home again only at 11786 ms and the call back at 12553 ms.
    #[inline(never)]
    fn ril_step(&mut self, rep: &mut Vec<u8>) {
        let t = since_us(self.t0) / 1000;
        let probe = self.probe;
        let data = CH_FMT0 + 1;
        // The data stack's line: chosen at its G#4602, which every step from the manifest on comes after.
        let cfg = self.line_cfg;
        let link = &mut self.link;
        let mut send = |rep: &mut Vec<u8>, ch: u8, id: u16, p: &[u8], what: &str| -> Option<u32> {
            match sit_request(link, ch, id, p) {
                Ok(tok) => {
                    if !what.is_empty() {
                        line(rep, alloc::format!("t={t} ms: -> {what} ch A#{ch} token A#{tok}\n"));
                    }
                    Some(tok)
                }
                Err(e) => {
                    line(rep, alloc::format!("t={t} ms: G#{id:04X} {} not sent on ch A#{ch}: {e}\n", sit_name(id)));
                    None
                }
            }
        };
        match self.ril {
            RIL_ASKED if probe >= 2 => {
                self.powered = true;
                send(rep, CH_FMT0, SIT_SET_RADIO_POWER, &[2, 0, 0, 0, 0, 0], "SIT_SET_RADIO_POWER on (G#800)");
                let on = send(rep, data, SIT_SET_RADIO_POWER, &[2, 0, 0, 0, 0, 0], "SIT_SET_RADIO_POWER on (G#800)");
                if probe >= 3 {
                    for ch in [CH_FMT0, data] {
                        send(rep, ch, SIT_GET_SIM_STATUS, &[], "");
                    }
                }
                self.ril = RIL_POWERED;
                // From stage G#10 on the data stack's manifest answered moves it on (`ril_frame`), at once if it already was; before G#10, the data stack's radio-on answer.
                self.ril_next = if probe < 6 { on.map(|tok| (data, SIT_SET_RADIO_POWER, tok)) } else { None };
                if probe >= 6 && self.manifest_in {
                    self.ril = RIL_MANIFEST;
                    self.ril_step(rep);
                }
            }
            RIL_POWERED => {
                if probe == 5 {
                    send(rep, data, SIT_SET_INITIAL_ATTACH_APN, &initial_attach_params(&VZW_STAGE_ATTACH), "SIT_SET_INITIAL_ATTACH_APN IMS IPV4V6 (roaming IPV6)");
                }
                if probe >= 4 {
                    send(rep, data, SIT_SET_PREFERRED_DATA_MODEM, &[1], "SIT_SET_PREFERRED_DATA_MODEM 1");
                    send(rep, data, SIT_SET_PS_SERVICE, &[1], "SIT_SET_PS_SERVICE on");
                }
                self.ril = RIL_DONE;
            }
            RIL_MANIFEST => {
                self.ril_next = send(rep, data, SIT_SET_UICC_SUBSCRIPTION, &[1], "SIT_SET_UICC_SUBSCRIPTION 1").map(|tok| (data, SIT_SET_UICC_SUBSCRIPTION, tok));
                self.ril = RIL_UICC;
            }
            RIL_UICC => {
                // The manifest's answer brought the setup here, and the manifest goes only at the data stack's G#4602, which sets the line: none here is a bug in that order, fail loud.
                let cfg = cfg.expect("the data stack's line is chosen before its profiles");
                let mut last = None;
                for p in cfg.profiles.iter() {
                    last = send(rep, data, SIT_SET_DATA_PROFILE, &data_profile_params(p), "").map(|tok| (data, SIT_SET_DATA_PROFILE, tok));
                }
                line(rep, alloc::format!("t={t} ms: -> SIT_SET_DATA_PROFILE x A#{} on ch A#{data}\n", cfg.profiles.len()));
                // The line's attach message after its profiles, where Android's RIL sends one (the Hologram line's capture, 2026-12-27); the setup then waits for its answer.
                if let Some(a) = &cfg.attach {
                    last = send(rep, data, SIT_SET_INITIAL_ATTACH_APN, &initial_attach_params(a), "SIT_SET_INITIAL_ATTACH_APN").map(|tok| (data, SIT_SET_INITIAL_ATTACH_APN, tok)).or(last);
                }
                self.ril_next = last;
                self.ril = RIL_PROFILES;
            }
            RIL_PROFILES => {
                let rats = cfg.expect("the data stack's line is chosen before its allowed networks").rats;
                self.ril_next = send(rep, data, SIT_SET_ALLOW_NETWORK, &rats.to_le_bytes(), &alloc::format!("SIT_SET_ALLOW_NETWORK G#{rats:X}")).map(|tok| (data, SIT_SET_ALLOW_NETWORK, tok));
                self.ril = RIL_ALLOWED;
            }
            RIL_ALLOWED => {
                send(rep, data, SIT_SET_PREFERRED_DATA_MODEM, &[1], "SIT_SET_PREFERRED_DATA_MODEM 1");
                send(rep, data, SIT_SET_PS_SERVICE, &[1], "SIT_SET_PS_SERVICE on");
                if probe != SERVICE {
                    for id in [SIT_GET_STACK_STATUS, SIT_GET_CARRIER_RESTRICTIONS_V2, 0x0700, 0x0703, 0x070B, 0x0711, 0x0750] {
                        send(rep, data, id, &[], "");
                    }
                }
                self.ril = RIL_DONE;
            }
            _ => self.ril = RIL_DONE,
        }
    }

    /// The other stack's setup (channel 245, the chip's other port), so a second line registers beside the data stack's: the same steps from its own manifest's answer on, each on the answer to the one before, with its own line's settings (`line_for` at its G#4602).
    /// As komodo's Android sent them to the stack that does not carry data (the frames of 2027-01-01): the SIM's applications, the data profiles and the attach message, the allowed networks.
    /// Not sent here: the preferred data modem and the packet service, which name the one stack that carries data.
    #[inline(never)]
    fn other_step(&mut self, rep: &mut Vec<u8>) {
        let t = since_us(self.t0) / 1000;
        let ch = CH_FMT0;
        // The manifest goes only at this stack's G#4602, which sets its line: none here is a bug in that order, fail loud.
        let cfg = self.line_other.expect("the other stack's line is chosen before its manifest");
        let link = &mut self.link;
        let mut send = |rep: &mut Vec<u8>, id: u16, p: &[u8], what: &str| -> Option<(u16, u32)> {
            match sit_request(link, ch, id, p) {
                Ok(tok) => {
                    if !what.is_empty() {
                        line(rep, alloc::format!("t={t} ms: -> {what} ch A#{ch} token A#{tok}\n"));
                    }
                    Some((id, tok))
                }
                Err(e) => {
                    line(rep, alloc::format!("t={t} ms: G#{id:04X} {} not sent on ch A#{ch}: {e}\n", sit_name(id)));
                    None
                }
            }
        };
        match self.ril_other {
            RIL_MANIFEST => {
                self.ril_other_next = send(rep, SIT_SET_UICC_SUBSCRIPTION, &[1], "SIT_SET_UICC_SUBSCRIPTION 1");
                self.ril_other = RIL_UICC;
            }
            RIL_UICC => {
                let mut last = None;
                for p in cfg.profiles.iter() {
                    last = send(rep, SIT_SET_DATA_PROFILE, &data_profile_params(p), "");
                }
                line(rep, alloc::format!("t={t} ms: -> SIT_SET_DATA_PROFILE x A#{} on ch A#{ch}\n", cfg.profiles.len()));
                if let Some(a) = &cfg.attach {
                    last = send(rep, SIT_SET_INITIAL_ATTACH_APN, &initial_attach_params(a), "SIT_SET_INITIAL_ATTACH_APN").or(last);
                }
                self.ril_other_next = last;
                self.ril_other = RIL_PROFILES;
            }
            RIL_PROFILES => {
                let rats = cfg.rats;
                send(rep, SIT_SET_ALLOW_NETWORK, &rats.to_le_bytes(), &alloc::format!("SIT_SET_ALLOW_NETWORK G#{rats:X}"));
                self.ril_other = RIL_DONE;
            }
            _ => self.ril_other = RIL_DONE,
        }
    }


    /// One RCM message on the data stack's channel that bears on the serving cell (`m` from its type byte: type, 0, id u16, length u16, then a response's token u32 and error byte, its parameters at 12; an indication's at 8). Location data: kept for `cell`, never logged.
    /// - The registration reply (G#0701) without error: the serving cell (`Serving::parse` reads only what the parameters hold: they are the CP's input). As the stack becomes registered, its network is asked for (SIT_GET_OPERATOR).
    /// - The operator reply (G#0702) without error, as the vendor's ProtocolNetOperatorAdapter reads it: six ASCII digits at the parameters' start, MCC then MNC, a `#` in the sixth for a two-digit MNC (then the short and long names, not read).
    /// - IND_NTW_STATE_CHANGED (G#070E): the registration asked again at once, as Android's RIL does, so a new serving cell is known without waiting for the backstop poll.
    #[inline(never)]
    fn cell_frame(&mut self, rep: &mut Vec<u8>, ch: u8, m: &[u8]) {
        let t = since_us(self.t0);
        match (m[0], u16::from_le_bytes([m[2], m[3]])) {
            (1, SIT_GET_PS_REG_STATE) if m.len() >= 12 && m[10] == 0 => {
                let s = Serving::parse(&m[12..]);
                if s.is_some() {
                    self.serving_at = t;
                }
                let was = self.serving.is_some_and(|o| matches!(o.state, 1 | 5));
                if s.is_some_and(|n| matches!(n.state, 1 | 5)) && !was {
                    if let Err(e) = sit_request(&mut self.link, ch, SIT_GET_OPERATOR, &[]) {
                        line(rep, alloc::format!("t={} ms: SIT_GET_OPERATOR not sent: {e}\n", t / 1000));
                    }
                }
                if s != self.serving {
                    self.serving = s;
                    cell_changed(Some(self));
                }
            }
            (1, SIT_GET_OPERATOR) if m.len() >= 12 + 6 && m[10] == 0 => {
                let d = &m[12..18];
                let digits = if d[5] == b'#' { 2 } else { 3 };
                if d[..3 + digits].iter().all(|c| c.is_ascii_digit()) {
                    let num = |s: &[u8]| s.iter().fold(0u16, |v, &c| v * 10 + (c - b'0') as u16);
                    let p = Some((num(&d[..3]), num(&d[3..3 + digits]), digits as u8));
                    if p != self.plmn {
                        self.plmn = p;
                        // The network by its code, so every registration names its carrier (owner, 2026-12-31: all three US carriers up).
                        line(rep, alloc::format!("t={} ms: ch A#{ch}: on network MCC A#{} MNC A#{} (A#{digits} digits)\n", t / 1000, num(&d[..3]), num(&d[3..3 + digits])));
                        cell_changed(Some(self));
                        // The settings page names the network too: its detail is published again at the next pass (`service_extras`).
                        self.detail_for = None;
                    }
                }
            }
            (2, 0x070E) => {
                if let Err(e) = sit_request(&mut self.link, ch, SIT_GET_PS_REG_STATE, &[]) {
                    line(rep, alloc::format!("t={} ms: SIT_GET_PS_REG_STATE not sent on ch A#{ch}: {e}\n", t / 1000));
                }
            }
            _ => {}
        }
    }

    fn new(t0: u64, probe: u8) -> Self {
        Online {
            t0,
            probe,
            done: [0; PP_QUEUES as usize],
            link: SitLink { frame: [0; 256], ch: [0; 256], packet: [0; 256], token: 0 },
            probed: false,
            powered: false,
            next_reg: 5_000_000,
            ril: RIL_ASKED,
            ril_next: None,
            manifest: None,
            manifest_in: false,
            line_cfg: None,
            line_other: None,
            manifest_other: None,
            ril_other: RIL_DONE,
            ril_other_next: None,
            reg_last: [None, None],
            nr_last: [None, None],
            sig_last: [0; 256],
            sig_len: 0,
            sig_logged: 0,
            sig_ask: 0,
            screen_sent: 0,
            camp_seen: [0; 2],
            mcc_said: 0,
            call_sent: false,
            call_retry: 0,
            call: None,
            rs_sent: false,
            pp_reports: 0,
            props: Vec::new(),
            rfs_st: Rfs { pull: None, read: None, files: Vec::new() },
            frames: 0,
            packets: 0,
            changes: 0,
            per_ch: [0; 256],
            sim: [None; 2],
            ril_more: [false; 2],
            last: (rd(CP2AP_MSG), rd(IPC + 0x80C), PHONE_ACTIVE.get()),
            dl: alloc::collections::VecDeque::new(),
            dl_dropped: 0,
            dl_bad: 0,
            ul_sent: 0,
            ul_full: 0,
            dl_log: 0,
            early_last: [u32::MAX; 10],
            early_left: EARLY_LINES,
            cp_wake: false,
            link_acks: 0,
            idle_since: None,
            suspends: 0,
            suspended_at: None,
            resumed_at: None,
            ul_log: 0,
            ctl_gen: None,
            rereg_seen: None,
            rereg_on: None,
            tracks_at: 0,
            detail_for: None,
            serving: None,
            serving_at: 0,
            plmn: None,
        }
    }

    /// The rmnet channel of the data call, once it is up: rmnet(cid - 1).
    fn call_ch(&self) -> Option<u8> {
        self.call.map(|c| CH_PDP_0 + c.cid - 1)
    }

    /// Until the CP's first frame (`cp_spoke`), in the first `EARLY_US` after INIT_END: every change of the link's shared words logged (the RX and TX rings' cursors, the CP's message and status words, CP2AP_WAKEUP, the link up or down), at most `EARLY_LINES` lines.
    /// What a CP that says nothing after INIT_END is doing: writing frames the AP does not read, waiting on the link, or silent (the 8a, 2026-11-13).
    #[inline(never)]
    fn early_watch(&mut self, rep: &mut Vec<u8>, wake: bool, down: bool) {
        if self.probed || self.early_left == 0 || since_us(self.t0) > EARLY_US {
            return;
        }
        let s = [rd(RXQ_HEAD), rd(RXQ_TAIL), rd(FMT_RXQ_HEAD), rd(FMT_RXQ_TAIL), rd(TXQ_HEAD), rd(TXQ_TAIL), rd(FMT_TXQ_HEAD), rd(FMT_TXQ_TAIL), rd(CP2AP_MSG), rd(IPC + 0x80C) << 2 | (wake as u32) << 1 | down as u32];
        if s == self.early_last {
            return;
        }
        self.early_last = s;
        self.early_left -= 1;
        line(rep, alloc::format!("t={} ms: early: raw rx A#{}/A#{} fmt rx A#{}/A#{} raw tx A#{}/A#{} fmt tx A#{}/A#{} (head/tail), cp2ap_msg G#{:X} status G#{:X}, CP2AP_WAKEUP {}, link {}\n", since_us(self.t0) / 1000, s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8], s[9] >> 2, wake as u8, if down { "down" } else { "up" }));
    }

    /// One pass: the CP's state words, the timed actions of the probe level, every frame waiting in the RAW and FMT RX rings (answered where the AP must answer), every DL packet. False once the CP has given up (CRASH_EXIT) or a ring is beyond reading: the caller stops.
    fn step(&mut self, rep: &mut Vec<u8>) -> bool {
        let taken0 = self.packets;
        // The CP's wakeup line: when it has something for the AP (downlink above all) it raises CP2AP_WAKEUP and waits for the link acknowledgement before it sends, as Android's driver gives it once the link is up. Ferros never powers the link down, so the link is always up: every rise is acknowledged at once. Without it the CP held downlink until some other doorbell happened to come (2026-10-31: a TCP reply 37 s late; Android, which acknowledges, never stalled in 60 fetches).
        let wake = CP2AP_WAKEUP.get();
        let down = LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed);
        self.early_watch(rep, wake, down);
        if wake != self.cp_wake && self.dl_log > 0 {
            line(rep, alloc::format!("t={} ms: CP2AP_WAKEUP {}{}\n", since_us(self.t0) / 1000, if wake { "rose" } else { "fell" }, if down { " (link down)" } else { "" }));
        }
        if wake && down {
            // The CP wants the link back (it has something for the AP): resume, as cp2ap_wakeup_work -> s5100_poweron_pcie does.
            let t1 = now();
            match resume() {
                Ok(()) => {
                    self.link_acks += 1;
                    self.resumed_at = Some(now());
                    if self.dl_log > 0 {
                        line(rep, alloc::format!("t={} ms: link resumed in A#{} us\n", since_us(self.t0) / 1000, since_us(t1)));
                    }
                }
                Err(e) => line(rep, alloc::format!("t={} ms: resume failed: {e}\n", since_us(self.t0) / 1000)),
            }
        } else if wake && !self.cp_wake {
            // The CP raised its line with the link already up: the acknowledgement it waits for.
            AP2CP_WAKEUP.out(true);
            unsafe { core::arch::asm!("dsb sy") };
            ring_doorbell(DB_LINK_ACK);
            self.link_acks += 1;
            trace(6);
        }
        if wake != self.cp_wake {
            trace(if wake { 7 } else { 8 });
        }
        // The CP idle (its line low) for 30 ms with nothing waiting to go up in any ring: the link down, as Android's driver does (cp2ap_suspend_work -> s5100_poweroff_pcie, its 30 ms wait and its pending-transmit check). Kept up, the CP sat half-suspended and did not ask for the link when downlink came: a TCP reply waited 32 s (2026-10-31). The service only: the diag stages keep the link as they find it.
        if !wake && self.cp_wake {
            self.idle_since = Some(now());
        }
        if wake {
            self.idle_since = None;
        }
        if let (Some(t1), false, true) = (self.idle_since, down, self.probe == SERVICE && link_suspends()) {
            let tx_idle = rd(TXQ_HEAD) == rd(TXQ_TAIL) && rd(FMT_TXQ_HEAD) == rd(FMT_TXQ_TAIL) && (0..2usize).all(|q| rd(PP_UL_INFO + 8 + 20 * q + 12) == rd(PP_UL_INFO + 8 + 20 * q + 16));
            if since_us(t1) > 30_000 && tx_idle && !CP2AP_WAKEUP.get() {
                suspend();
                self.idle_since = None;
                self.suspends += 1;
                self.suspended_at = Some(now());
                if self.dl_log > 0 {
                    line(rep, alloc::format!("t={} ms: CP idle: link down\n", since_us(self.t0) / 1000));
                }
            }
        }
        self.cp_wake = wake;
        let t0 = self.t0;
        let probe = self.probe;
        let tests = probe == 8;
        let frame_cap = if probe == SERVICE { 0 } else { 256 };
        let now_s = (rd(CP2AP_MSG), rd(IPC + 0x80C), PHONE_ACTIVE.get());
        if now_s != self.last && self.changes < 32 {
            line(rep, alloc::format!("t={} ms: cp2ap_msg G#{:X} cp2ap_status G#{:X} PHONE_ACTIVE {}\n", since_us(t0) / 1000, now_s.0, now_s.1, now_s.2 as u32));
            self.changes += 1;
            if now_s.0 as u16 == CRASH_EXIT {
                line(rep, alloc::format!("  CRASH_EXIT: the CP gave up\n"));
                return false;
            }
        }
        // PHONE_ACTIVE fallen while online is the CP's crash or its own reset, as Android's driver takes it (modem_ctrl_s5100.c `cp_active_handler`: the line low with the modem online is a crash exit), whatever cp2ap_msg says.
        // The service goes on and the CP is left as it is: release Ter 630dc014 ended the service here so main.rs took the CP down and up, and the owner's Pro restarted cold about A#50 s after every such line (six boots between 22:18 and 22:43 on 2026-12-07, each flash log ending with this line and then "boot cold").
        // What in the down and up restarts the device is not known (nothing after this line reached the flash log), so the recovery waits for that to be measured on a development device.
        // The Pro, 2026-12-07, release Ter: the line fell A#22746 ms after the handshake with cp2ap_msg still G#83, the service stayed online with its call marked up, and every send of the next hour ended "the CP did not raise CP2AP_WAKEUP", so no packet left the device and a fresh install's restore brought no capsule.
        // Outside the logged changes' count of 32, and in the flash log with what the link was doing, which the console of that boot no longer held: why the CP crashed is not known yet.
        if self.last.2 && !now_s.2 {
            let ago = |t: Option<u64>| t.map_or(alloc::string::String::from("never"), |t| alloc::format!("A#{} ms before", since_us(t) / 1000));
            crate::hw::keep(&alloc::format!("modem: t={} ms: PHONE_ACTIVE fell with the service online: the CP crashed or reset itself; the service goes on and the CP is left as it is. cp2ap_msg G#{:X} cp2ap_status G#{:X}; link down {}, CP2AP_WAKEUP {}, AP2CP_WAKEUP {}; link suspends A#{} (the last {}), acknowledgements A#{} (the last resume {}), sends the CP's wakeup line left unanswered A#{}, doorbells refused A#{}; DL packets A#{}, UL sent A#{}, refused full A#{}; raw rx A#{}/A#{} fmt rx A#{}/A#{} raw tx A#{}/A#{} fmt tx A#{}/A#{} (head/tail)", since_us(t0) / 1000, now_s.0, now_s.1, LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) as u8, CP2AP_WAKEUP.get() as u8, AP2CP_WAKEUP.get() as u8, self.suspends, ago(self.suspended_at), self.link_acks, ago(self.resumed_at), WAKES_UNANSWERED.load(core::sync::atomic::Ordering::Relaxed), DOORBELLS_REFUSED.load(core::sync::atomic::Ordering::Relaxed), self.packets, self.ul_sent, self.ul_full, rd(RXQ_HEAD), rd(RXQ_TAIL), rd(FMT_RXQ_HEAD), rd(FMT_RXQ_TAIL), rd(TXQ_HEAD), rd(TXQ_TAIL), rd(FMT_TXQ_HEAD), rd(FMT_TXQ_TAIL)));
            crate::hw::keep(&alloc::format!("modem: link drops told to the CP A#{}, acknowledged A#{}, in L2 A#{}; the link's last events:{}", PME_SENT.load(core::sync::atomic::Ordering::Relaxed), PME_ACKED.load(core::sync::atomic::Ordering::Relaxed), PME_L2.load(core::sync::atomic::Ordering::Relaxed), trace_text()));
        }
        self.last = now_s;
        if probe == SERVICE {
            self.service_extras(rep);
        }
        let link = &mut self.link;
        // Stage G#12: the internet data call once the data stack is home (registration state 1) or roaming (5): one SIT_SETUP_DATA_CALL on the line's internet APN, as Android's RIL sends it after registering.
        // A line with no access point name known gets no call, said once: none is guessed.
        if probe >= 8 && !self.call_sent && since_us(t0) > self.call_retry && matches!(self.reg_last[1], Some([1 | 5, ..])) {
            self.call_sent = true;
            match self.line_cfg.and_then(|l| l.data) {
                Some((apn, types)) => match sit_request(link, CH_FMT0 + 1, SIT_SETUP_DATA_CALL, &setup_data_call_params(apn, types, DATA_CID)) {
                    Ok(tok) => line(rep, alloc::format!("t={} ms: -> SIT_SETUP_DATA_CALL {} cid G#{DATA_CID:X} ch A#{} token A#{tok}\n", since_us(t0) / 1000, alloc::string::String::from_utf8_lossy(apn), CH_FMT0 + 1)),
                    Err(e) => line(rep, alloc::format!("t={} ms: SIT_SETUP_DATA_CALL not sent: {e}\n", since_us(t0) / 1000)),
                },
                None => line(rep, alloc::format!("t={} ms: registered, and no data call: this line's access point name is not known\n", since_us(t0) / 1000)),
            }
        }
        // Stage G#12's test: a second after the call is up, one IPv6 router solicitation and one ICMPv6 echo request up its rmnet channel: the reply coming back down proves both packet paths.
        if let (true, false, Some(c)) = (tests, self.rs_sent, self.call) {
            if since_us(t0) > c.t_up + 1_000_000 {
                self.rs_sent = true;
                let ch = CH_PDP_0 + c.cid - 1;
                let iid: [u8; 8] = c.v6[8..].try_into().unwrap();
                match pktproc_ul_send(ch, &router_solicitation(&iid)) {
                    Ok(()) => line(rep, alloc::format!("t={} ms: -> UL IPv6 router solicitation on ch A#{ch} (cid G#{:X})\n", since_us(t0) / 1000, c.cid)),
                    Err(e) => line(rep, alloc::format!("t={} ms: router solicitation not sent: {e}\n", since_us(t0) / 1000)),
                }
                match pktproc_ul_send(ch, &echo_request(&c.v6, &PING_TARGET)) {
                    Ok(()) => line(rep, alloc::format!("t={} ms: -> UL ICMPv6 echo request to a public resolver on ch A#{ch}\n", since_us(t0) / 1000)),
                    Err(e) => line(rep, alloc::format!("t={} ms: echo request not sent: {e}\n", since_us(t0) / 1000)),
                }
            }
        }
        // Stage G#12's test: every 4 s once the call is up, the packet queues' pointers: UL fore/rear per queue (rear moving = the CP took a packet), DL fore/rear per queue.
        if let (true, Some(c)) = (tests, self.call) {
            if since_us(t0) > c.t_up + 2_000_000 + 4_000_000 * self.pp_reports as u64 && self.pp_reports < 8 {
                self.pp_reports += 1;
                let mut s = alloc::string::String::new();
                for q in 0..2usize {
                    let e = PP_UL_INFO + 8 + 20 * q;
                    s.push_str(&alloc::format!(" UL{q} A#{}/A#{}", rd(e + 12), rd(e + 16)));
                }
                for q in 0..PP_QUEUES {
                    s.push_str(&alloc::format!(" DL{q} A#{}/A#{}", rd(pp_qinfo(q) + 12), rd(pp_qinfo(q) + 16)));
                }
                line(rep, alloc::format!("t={} ms: queues (fore/rear):{s}; ap2cp G#{:X} cp2ap G#{:X}\n", since_us(t0) / 1000, rd(AP2CP_MSG), rd(CP2AP_MSG)));
            }
        }
        // The data registration polled every 5 s (the stage watch), or every 64 s once the service has its call (the CP's indications carry the changes; the poll is the backstop).
        if probe >= 3 && self.probed && since_us(t0) > self.next_reg {
            self.next_reg += if probe == SERVICE && self.call.is_some() { 64_000_000 } else { 5_000_000 };
            for ch in [CH_FMT0, CH_FMT0 + 1] {
                if let Err(e) = sit_request(link, ch, SIT_GET_PS_REG_STATE, &[]) {
                    line(rep, alloc::format!("t={} ms: SIT_GET_PS_REG_STATE not sent on ch A#{ch}: {e}\n", since_us(t0) / 1000));
                }
            }
        }
        // The screen's state, once the radio is on and at every change after (read every pass, a memory read: its change wakes the service loop): Android's RIL says so at each screen change, and the CP holds its signal reports and stretches its own wakeups while it takes the screen for off. Then the signal asked for on the data stack's channel every 2 s while it is registered and the screen is on.
        if probe >= 3 && self.powered {
            let want = if ferros_sys::pref(ferros_sys::PREF_SCREEN_OFF) == 1 { 2 } else { 1 };
            if want != self.screen_sent {
                self.screen_sent = want;
                for ch in [CH_FMT0, CH_FMT0 + 1] {
                    if let Err(e) = sit_request(link, ch, SIT_SET_SCREEN_STATE, &[(want == 1) as u8, 0, 0, 0]) {
                        line(rep, alloc::format!("t={} ms: SIT_SET_SCREEN_STATE not sent on ch A#{ch}: {e}\n", since_us(t0) / 1000));
                    }
                }
                line(rep, alloc::format!("t={} ms: screen {} told to the CP; link suspends so far A#{}, acknowledgements A#{}\n", since_us(t0) / 1000, if want == 1 { "on" } else { "off" }, self.suspends, self.link_acks));
            }
        }
        if probe >= 3 && self.screen_sent == 1 && matches!(self.reg_last[1], Some([1 | 5, ..])) && since_us(t0) > self.sig_ask {
            self.sig_ask = since_us(t0) + 2_000_000;
            if let Err(e) = sit_request(link, CH_FMT0 + 1, SIT_GET_SIGNAL_STRENGTH, &[]) {
                line(rep, alloc::format!("t={} ms: SIT_GET_SIGNAL_STRENGTH not sent: {e}\n", since_us(t0) / 1000));
            }
        }
        for (name, base, len_max, headr, tailr) in [("raw", RX_RING, RX_RING_LEN, RXQ_HEAD, RXQ_TAIL), ("fmt", FMT_RX_RING, FMT_RX_RING_LEN, FMT_RXQ_HEAD, FMT_RXQ_TAIL)] {
            let head = rd(headr);
            let tail = rd(tailr);
            if head >= len_max || tail >= len_max || head == tail {
                continue;
            }
            let at = |o: u32| rd8(base + ((tail + o) % len_max) as usize);
            if at(0) != 0xCD || at(1) != 0xAB {
                line(rep, alloc::format!("t={} ms: {name} head {head} tail {tail}: no frame header (G#{:02X}{:02X}), ring left\n", since_us(t0) / 1000, at(1), at(0)));
                return false;
            }
            let flen = (at(6) as u32 | (at(7) as u32) << 8).max(12);
            let ch = at(8);
            self.per_ch[ch as usize] += 1;
            // The CP's answers about the GNSS core (channel 240) to the GPS driver's waiting command.
            if name == "raw" && ch == CH_GNSS_BOOT {
                let body: Vec<u8> = (12..flen).map(|i| at(i)).collect();
                gnss_answer(rep, since_us(t0) / 1000, &body);
            }
            // The radio's setup opens on the CP's first frame (`cp_spoke`), the rest of it on the CP's answers (`ril_step`).
            if probe >= 1 && !self.probed {
                self.cp_spoke(rep);
            }
            // Stage G#11: the gipc service on oem_ipc3 (channel 132) — a request {1 type 0, 2 channel, 3 service hash, 4 method hash, 7 sequence, payload} is answered as Android answers the CP's temperature report: {1 type 1, the same channel, hashes and sequence}, no payload.
            if probe >= 7 && name == "fmt" && ch == 132 {
                let body: Vec<u8> = (0..flen - 12).map(|i| at(12 + i)).collect();
                if let Some(f) = pb_fields(&body) {
                    let g = |n: u32| f.iter().find(|x| x.num == n).map(|x| x.val);
                    if let (Some(0), Some(GIPC_UECAP_FILE), Some(GIPC_READ), Some(seq)) = (g(1), g(3), g(4), g(7)) {
                        // A UE capability file read is a stream of its own (`gipc_file_read`): the bare response below would end the call with no file in it.
                        let req = f.iter().find(|x| x.num == 5).map(|x| x.bytes).unwrap_or(&[]);
                        gipc_file_read(rep, since_us(t0) / 1000, &mut self.link, seq, req);
                    } else if let (Some(0), Some(svc), Some(m), Some(seq)) = (g(1), g(3), g(4), g(7)) {
                        let mut r = alloc::vec![0x08, 0x01, 0x10, 0x84, 0x01, 0x1D];
                        r.extend_from_slice(&(svc as u32).to_le_bytes());
                        r.push(0x25);
                        r.extend_from_slice(&(m as u32).to_le_bytes());
                        r.push(0x38);
                        pb_put_varint(&mut r, seq);
                        match fmt_send(&mut self.link, 132, &r) {
                            Ok(()) if probe != SERVICE => line(rep, alloc::format!("t={} ms: gipc response to G#{svc:X}/G#{m:X} seq A#{seq}\n", since_us(t0) / 1000)),
                            Ok(()) => {}
                            Err(e) => line(rep, alloc::format!("  gipc response not sent: {e}\n")),
                        }
                    }
                }
            }
            if probe >= 1 && name == "fmt" && ch == CH_MODEM_SVC {
                let body: Vec<u8> = (0..flen - 12).map(|i| at(12 + i)).collect();
                if let Some(replies) = modem_svc(rep, since_us(t0) / 1000, &body, &mut self.props) {
                    for reply in replies {
                        // The FMT ring is 4 KiB: a burst of replies waits for the CP to drain it, up to 200 ms a frame.
                        let t1 = now();
                        let mut r = fmt_send(&mut self.link, CH_MODEM_SVC, &reply);
                        while r.is_err() && since_us(t1) < 200_000 {
                            nap();
                            r = fmt_send(&mut self.link, CH_MODEM_SVC, &reply);
                        }
                        if let Err(e) = r {
                            line(rep, alloc::format!("  modem_svc reply not sent: {e}\n"));
                            break;
                        }
                    }
                }
            }
            // While a TRACE runs, every RAW-ring frame on a channel the service does not otherwise read (not the remote-file service, not the call's) is logged by channel, link cfg and length: a reply that comes down somewhere unexpected shows up here.
            if self.dl_log > 0 && name == "raw" && ch != CH_RFS && Some(ch) != self.call_ch() {
                line(rep, alloc::format!("t={} ms: raw ring frame on ch A#{ch}, cfg G#{:02X}{:02X}, len A#{flen}\n", since_us(t0) / 1000, at(5), at(4)));
            }
            // The call's packets also come down the RAW ring as SIT frames on its rmnet channel (2026-10-29: the answers to UDP DNS queries did, while an ICMPv6 echo reply came through pktproc): the frame's payload is the IP packet, queued for `rmnet` like a pktproc one.
            if probe == SERVICE && name == "raw" && Some(ch) == self.call_ch() {
                let n = flen - 12;
                if n == 0 || n > PP_MAX_PACKET {
                    self.dl_bad += 1;
                } else {
                    if self.dl_log > 0 {
                        self.dl_log -= 1;
                        let v: Vec<u8> = (0..n.min(64)).map(|i| at(12 + i)).collect();
                        line(rep, alloc::format!("t={} ms: DL raw ring ch A#{ch} cfg G#{:02X}{:02X}: {}\n", since_us(t0) / 1000, at(5), at(4), ul_shape(&v, true)));
                    }
                    if self.dl.len() == DL_QUEUE {
                        self.dl.pop_front();
                        self.dl_dropped += 1;
                    }
                    self.dl.push_back((0..n).map(|i| at(12 + i)).collect());
                    self.packets += 1;
                }
            }
            // The remote-file service answers for itself (rfs logs each request, never the data); its frames are not logged raw.
            let served_rfs = probe >= 1 && name == "raw" && ch == CH_RFS;
            if served_rfs {
                let body: Vec<u8> = (0..flen - 12).map(|i| at(12 + i)).collect();
                rfs(rep, since_us(t0) / 1000, &body, &mut self.link, &mut self.rfs_st);
            }
            // A RIL message: the RCM header (type, id, length, then token and error for a response) decoded; the parameters as their first 16 bytes at most. The frame length is the CP's: a frame too short for the header it claims is logged raw below instead of read past its end.
            let ril = ch == CH_FMT0 || ch == CH_FMT0 + 1;
            // A RIL message longer than one frame comes as several (the CP's side of `ring_send`'s cut): cfg bit 15 on the first, bit 14 on the last, both on a message of one frame, neither on a frame between, so bit 14 clear says more follow.
            // Measured 2026-12-27 night (husky): the chip's four pending notifications, a RIL message of A#5095 bytes in three frames, cfg G#8202, G#0201, G#4200; until then only the first frame's pattern was taken for "more", the middle frame ended the message short and the answer did not read (status 6).
            // Only the first carries the RIL header: a later piece is the message's next bytes and is never read as a header. Measured 2026-12-27 (husky): the eUICC's pending notifications, a RIL message of A#2561 bytes, its first frame carrying A#2020 of the parameters.
            let more = at(5) & 0x40 == 0;
            let piece = ril && self.ril_more[(ch - CH_FMT0) as usize];
            if ril {
                self.ril_more[(ch - CH_FMT0) as usize] = more;
            }
            if piece {
                let bytes: Vec<u8> = (12..flen).map(|i| at(i)).collect();
                // The eUICC's answer whole, when this piece ends it.
                if let Some((h, body)) = euicc_piece(ch, &bytes, !more) {
                    euicc_answer(rep, since_us(t0) / 1000, &mut self.link, ch, &h, &body);
                }
            }
            let ril = ril && !piece;
            // The carrier-config handshake and the radio's setup (`ril_frame`): the RCM header, a response's token and error included (12 bytes; an indication needs only its 8).
            if ril && flen >= 12 + 8 {
                let mut h = [0u8; 12];
                for (i, b) in h.iter_mut().enumerate().take((flen - 12).min(12) as usize) {
                    *b = at(12 + i as u32);
                }
                // The ICCID a G#4602 indication carries (message offsets G#C to G#1F, `ril_frame`), for the line's settings; never logged.
                // WHY the length test: the frame's length is the CP's, and `at` past it reads the ring's next frame. A G#4602 too short for the field gives no ICCID, and the line then takes the default settings.
                let iccid: Vec<u8> = if h[0] == 2 && u16::from_le_bytes([h[2], h[3]]) == 0x4602 && flen >= 12 + 0x20 { (0xC..0x20).map(|i| at(12 + i)).collect() } else { Vec::new() };
                self.ril_frame(rep, ch, flen - 12, &h, &iccid);
                // The CP says a stack's SIM status changed (G#210): asked again, so what is kept is the card as it is now and not as it was at the radio's power-on.
                if h[0] == 2 && u16::from_le_bytes([h[2], h[3]]) == 0x0210 {
                    let _ = sit_request(&mut self.link, ch, SIT_GET_SIM_STATUS, &[]);
                }
                // A stack's SIM status answered (G#200, no error): its card state and application count kept for STATE, and said when they change.
                if h[0] == 1 && u16::from_le_bytes([h[2], h[3]]) == SIT_GET_SIM_STATUS && h[10] == 0 && h[11] == 0 && flen >= 27 {
                    let now = Some((at(24), at(26)));
                    let k = (ch - CH_FMT0) as usize;
                    if self.sim[k] != now {
                        self.sim[k] = now;
                        line(rep, alloc::format!("t={} ms: SIM status ch A#{ch}: card G#{:X}, A#{} applications\n", since_us(t0) / 1000, at(24), at(26)));
                    }
                }
                // An answer to the eUICC's exchange (`euicc_answer`): a response on the eUICC's stack to one of its three messages, its parameters whole (the chip's reply; never logged).
                if h[0] == 1 && matches!(u16::from_le_bytes([h[2], h[3]]), SIT_SIM_OPEN_CHANNEL | SIT_SIM_TRANSMIT_APDU_CHANNEL | SIT_SIM_CLOSE_CHANNEL) {
                    let body: Vec<u8> = (24..flen).map(|i| at(i)).collect();
                    // The first frame of several: kept until the last piece comes (`euicc_piece`).
                    if more {
                        euicc_first(ch, &h, body);
                    } else {
                        euicc_answer(rep, since_us(t0) / 1000, &mut self.link, ch, &h, &body);
                    }
                }
            }
            let rcm_hdr = if at(12) == 2 { 8 } else { 12 };
            // The SIM's file-data and status chatter (G#210, G#246, G#248, G#24F) is counted, not logged: it is long, frequent and identity.
            let quiet = served_rfs || ril && flen >= 16 && matches!(at(14) as u16 | (at(15) as u16) << 8, 0x020E | 0x020F | 0x0210 | 0x0246 | 0x0247 | 0x0248 | 0x024F);
            // The CP's answer to a network choice (`net_select`): said with its error byte (the response header's byte 10).
            // WHY the length test: the frame is the CP's, and a response shorter than its 12-byte header has no error byte to read.
            if ril && flen >= 12 + 12 && at(12) == 1 && matches!(at(14) as u16 | (at(15) as u16) << 8, SIT_SET_NET_AUTO | SIT_SET_NET_MANUAL) {
                line(rep, alloc::format!("t={} ms: ch A#{ch} network choice G#{:04X} answered: error A#{}\n", since_us(t0) / 1000, at(14) as u16 | (at(15) as u16) << 8, at(22)));
            }
            // A change in a stack's data registration (state, reject cause, RAT: the reply's first 4 bytes) is logged past the frame cap too.
            if ril && at(12) == 1 && (at(14) as u16 | (at(15) as u16) << 8) == 0x0701 && flen >= 12 + 12 + 4 {
                let st = [at(24), at(25), at(26), at(27)];
                let k = (ch - CH_FMT0) as usize;
                if self.reg_last[k] != Some(st) {
                    self.reg_last[k] = Some(st);
                    line(rep, alloc::format!("t={} ms: ch A#{ch} PS registration now {} (A#{} ms from power-on)\n", since_us(t0) / 1000, hexs(&|i| st[i as usize], 4), since_up_ms()));
                    self.publish_status();
                }
                // The channel and the three 5G flags ride past the base fields (parameters 35 to 41), and a change in them is said too.
                // WHY the length test: the reply is the CP's and a short one holds none of them (the vendor reader's own test at 42); without it `at` would read the next frame's bytes as flags.
                if flen >= 24 + 42 {
                    let nr = (u32::from_le_bytes([at(24 + 35), at(24 + 36), at(24 + 37), at(24 + 38)]), [at(24 + 39), at(24 + 40), at(24 + 41)]);
                    if self.nr_last[k] != Some(nr) {
                        self.nr_last[k] = Some(nr);
                        line(rep, alloc::format!("t={} ms: ch A#{ch} PS registration: technology A#{}, channel A#{}, EN-DC available A#{}, DCNR restricted A#{}, NR available A#{}\n", since_us(t0) / 1000, st[3], nr.0, nr.1[0], nr.1[1], nr.1[2]));
                    }
                }
            }
            // The serving cell for `cell` (docs/LOCATION.md): the data stack's registration and operator replies and its network-state indication, the RCM message copied out and read out of line (`cell_frame`: written inline, this loop outgrew the masked build's branch reach).
            if ril && ch == CH_FMT0 + 1 && flen >= 12 + 8 && matches!((at(12), at(14) as u16 | (at(15) as u16) << 8), (1, SIT_GET_PS_REG_STATE) | (1, SIT_GET_OPERATOR) | (2, 0x070E)) {
                let m: Vec<u8> = (12..flen).map(|i| at(i)).collect();
                self.cell_frame(rep, ch, &m);
            }
            // The signal, whole (up to 256 bytes), past the cap too: the indication (G#0906, parameters after its 8-byte header) or the reply to SIT_GET_SIGNAL_STRENGTH (G#0900, after its 12, error 0), the same parameters (ProtocolSignalStrengthAdapter reads the reply's from G#C as the indication's). Kept at each change, logged at a change of length or once a 16 s.
            let sig_at = match (at(12), at(14) as u16 | (at(15) as u16) << 8) {
                (2, 0x0906) => 12 + 8,
                (1, SIT_GET_SIGNAL_STRENGTH) if at(22) == 0 => 12 + 12,
                _ => 0,
            };
            if ril && sig_at != 0 && flen >= sig_at {
                let n = (flen - sig_at).min(256);
                let mut s = [0u8; 256];
                for i in 0..n {
                    s[i as usize] = at(sig_at + i);
                }
                if n != self.sig_len || s != self.sig_last {
                    let log = n != self.sig_len || self.sig_logged == 0 || since_us(self.sig_logged) > 16_000_000;
                    self.sig_last = s;
                    self.sig_len = n;
                    if log {
                        self.sig_logged = now();
                        line(rep, alloc::format!("t={} ms: ch A#{ch} signal now A#{n} bytes: {}\n", since_us(t0) / 1000, hexs(&|i| s[i as usize], n)));
                    }
                    self.publish_status();
                }
            }
            // A data-call reply, past the cap too: the RCM error, then the call's status (u16), id, active flag and PDP type (params G#0..G#4); the addresses, DNS and gateway after them are the line's and stay hidden. The reply is 304 bytes; one too short for the fields read here is the CP's malformed input and is not taken.
            if ril && at(12) == 1 && (at(14) as u16 | (at(15) as u16) << 8) == SIT_SETUP_DATA_CALL && flen >= 12 + 0x8D {
                line(rep, alloc::format!("t={} ms: ch A#{ch} data call reply: error G#{:X}, status G#{:X}, cid G#{:X}, active A#{}, PDP type A#{}\n", since_us(t0) / 1000, at(22), at(24) as u16 | (at(25) as u16) << 8, at(26), at(27), at(28)));
                if at(22) == 0 && at(24) == 0 && at(25) == 0 && at(27) != 0 {
                    let m = |o: u32| at(12 + o);
                    let mut c = Call { t_up: since_us(t0), cid: m(0xE), pdp: m(0x10), v4: [0; 4], v6: [0; 16], dns4: [0; 4], dns6: [0; 16], mtu: m(0x8B) as u16 | (m(0x8C) as u16) << 8 };
                    for i in 0..4 {
                        c.v4[i] = m(0x11 + i as u32);
                        c.dns4[i] = m(0x26 + i as u32);
                    }
                    for i in 0..16 {
                        c.v6[i] = m(0x15 + i as u32);
                        c.dns6[i] = m(0x2A + i as u32);
                    }
                    line(rep, alloc::format!("t={} ms: data call up on rmnet ch A#{}, MTU A#{} (A#{} ms from power-on)\n", since_us(t0) / 1000, CH_PDP_0 + c.cid - 1, c.mtu, since_up_ms()));
                    self.call = Some(c);
                    self.publish_status();
                } else {
                    // Refused: asked again in 16 s, while still registered.
                    self.call_sent = false;
                    self.call_retry = since_us(t0) + 16_000_000;
                }
            }
            // The CP's list of calls (SIT_IND_DATA_CALL_LIST_CHANGED on the data stack): a count, then entries of 292 bytes laid out as the setup reply's parameters (status u16, call id, active, PDP type, …; Android's trace, 2026-10-29). Our call missing or inactive there is a call lost (the network dropped it, or the stack left the network): forgotten, and set up again once the stack is registered.
            if self.call.is_some() && ch == CH_FMT0 + 1 && at(12) == 2 && (at(14) as u16 | (at(15) as u16) << 8) == 0x0604 && flen >= 12 + 8 + 1 {
                let n = at(20) as u32;
                let cid = self.call.map(|c| c.cid).unwrap_or(0);
                // Only the entries the frame holds (the count is the CP's): their call id and active flag.
                let alive = (0..n).take_while(|k| 12 + 8 + 1 + k * 292 + 4 <= flen).any(|k| at(21 + k * 292 + 2) == cid && at(21 + k * 292 + 3) != 0);
                if !alive {
                    line(rep, alloc::format!("t={} ms: data call cid G#{cid:X} lost (A#{n} calls listed); set up again once registered\n", since_us(t0) / 1000));
                    self.call = None;
                    self.call_sent = false;
                    self.call_retry = since_us(t0) + 2_000_000;
                }
            }
            // The camp, NITZ and MCC indications (`ind_frame`: out of line, this loop outgrew the masked build's branch reach).
            if ril && at(12) == 2 && flen >= 12 + 8 {
                self.ind_frame(rep, ch, flen, &at);
            }
            if quiet {
                // Counted in per_ch only.
            } else if ril && flen >= 12 + rcm_hdr && self.frames < frame_cap {
                let b = |i: u32| at(12 + i);
                let (ty, id, len) = (b(0), b(2) as u16 | (b(3) as u16) << 8, b(4) as u32 | (b(5) as u32) << 8);
                let kind = match ty {
                    0 => "request",
                    1 => "response",
                    2 => "indication",
                    _ => "type?",
                };
                let tok = b(6) as u32 | (b(7) as u32) << 8 | (b(8) as u32) << 16 | (b(9) as u32) << 24;
                let params = |i: u32| b(rcm_hdr + i);
                // Parameters only for messages that carry no identity (sit_shown); the rest by header alone.
                // Registration replies: the state, reject cause and radio technology (the first 4 bytes); the area and cell ids after them are location and stay hidden.
                let np = if id == 0x0700 || id == 0x0701 { (flen - 12 - rcm_hdr).min(4) } else if sit_shown(id) { (flen - 12 - rcm_hdr).min(16) } else { 0 };
                // SIM status (G#200): the card state, the application count, and each application's first 5 bytes (type, state, personalisation, PIN states); the AIDs and labels after them stay hidden.
                if id == 0x0200 && ty == 1 && flen - 12 >= rcm_hdr + 3 {
                    let apps = params(2) as u32;
                    let mut s = alloc::format!("card G#{:X} apps A#{apps}", params(0));
                    for k in 0..apps.min(4) {
                        if flen - 12 >= rcm_hdr + 3 + 63 * k + 5 {
                            s.push_str(&alloc::format!(" [{}]", hexs(&|i| params(3 + 63 * k + i), 5)));
                        }
                    }
                    line(rep, alloc::format!("t={} ms: fmt ch A#{ch} SIM status: {s}\n", since_us(t0) / 1000));
                }
                let resp = if ty == 1 { alloc::format!(" token A#{tok} error G#{:X}", b(10)) } else { alloc::string::String::new() };
                line(rep, alloc::format!("t={} ms: fmt ch A#{ch} SIT {kind} G#{id:04X} {} len A#{len}{resp}: {}\n", since_us(t0) / 1000, sit_name(id), hexs(&params, np)));
                self.frames += 1;
            } else if self.frames < frame_cap {
                let named = ch == 41 || (129..=136).contains(&ch);
                let n = (flen - 12).min(if named { 160 } else { 32 });
                let body = |i: u32| at(12 + i);
                let mut txt = alloc::string::String::new();
                if named {
                    for i in 0..n {
                        let b = body(i);
                        txt.push(if (0x20..0x7F).contains(&b) { b as char } else { '.' });
                    }
                }
                line(rep, alloc::format!("t={} ms: {name} ch A#{ch} cfg G#{:02X}{:02X} len A#{flen}: {} |{txt}|\n", since_us(t0) / 1000, at(5), at(4), hexs(&body, n)));
                self.frames += 1;
            }
            wr(tailr, (tail + ((flen + 7) & !7)) % len_max);
        }
        let call_ch = self.call_ch();
        for q in 0..PP_QUEUES {
            let rear = rd(pp_qinfo(q) + 16);
            if rear >= PP_NUM_DESC {
                line(rep, alloc::format!("t={} ms: pktproc q{q} rear_ptr A#{rear} out of range, queue left\n", since_us(t0) / 1000));
                return false;
            }
            while self.done[q as usize] != rear {
                let i = self.done[q as usize];
                let d = rd64(pp_desc(q, i));
                let w = rd64(pp_desc(q, i) + 8);
                let (len, ch) = (w as u16 as u32, (w >> 48) as u8);
                let b = pp_buf_ap(q, i);
                let body = |o: u32| rd8(b + o as usize);
                if self.packets < 32 && probe != SERVICE {
                    // The IP header's version and protocol (IPv6: next header, and an ICMPv6 message's type), never its addresses: they are the line's and its peers'.
                    let ip = match body(0) >> 4 {
                        4 if len >= 20 => alloc::format!("IPv4 protocol A#{}", body(9)),
                        6 if len >= 41 && body(6) == 58 => alloc::format!("IPv6 ICMPv6 type A#{}", body(40)),
                        6 if len >= 40 => alloc::format!("IPv6 next header A#{}", body(6)),
                        v => alloc::format!("first nibble G#{v:X}"),
                    };
                    line(rep, alloc::format!("t={} ms: pktproc q{q} desc A#{i} ch A#{ch} len A#{len} done {}: {ip}\n", since_us(t0) / 1000, (d & PP_DONE != 0) as u32));
                }
                if self.dl_log > 0 {
                    self.dl_log -= 1;
                    let v: Vec<u8> = (0..len.min(64)).map(body).collect();
                    line(rep, alloc::format!("t={} ms: DL q{q} ch A#{ch}: {}\n", since_us(t0) / 1000, ul_shape(&v, true)));
                }
                self.packets += 1;
                // The service keeps the call's packets for `rmnet`. The length is the CP's: one beyond the largest packet it was told it may write (or empty) is malformed and dropped, never read past its buffer.
                if probe == SERVICE && Some(ch) == call_ch {
                    if len == 0 || len > PP_MAX_PACKET {
                        self.dl_bad += 1;
                    } else {
                        if self.dl.len() == DL_QUEUE {
                            self.dl.pop_front();
                            self.dl_dropped += 1;
                        }
                        self.dl.push_back((0..len).map(body).collect());
                    }
                }
                // Repost at fore (Linux's refill): the slot one behind the rear is free now that its packet is read.
                let fore = rd(pp_qinfo(q) + 12);
                pp_post(q, fore);
                unsafe { core::arch::asm!("dsb sy") };
                wr(pp_qinfo(q) + 12, (fore + 1) % PP_NUM_DESC);
                self.done[q as usize] = (i + 1) % PP_NUM_DESC;
            }
        }
        // Downlink taken this pass: SEND_DATA and the doorbell, as Android's driver does within ~1.4 ms of each downlink interrupt whether or not it has anything to send (kprobes on pcie_send_ap2cp_irq and pktproc_irq_handler, 2026-10-31: 527 of 687 downlink interrupts followed by G#81 within 5 ms). Without it the CP held a TCP reply for up to the next message the AP happened to send — once 37 s, released by the 64 s registration poll.
        if self.packets != taken0 && !LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) {
            unsafe { core::arch::asm!("dsb sy") };
            wr(AP2CP_MSG, INT_SEND_DATA);
            unsafe { core::arch::asm!("dsb sy") };
            ring_doorbell(DB_MSG);
        }
        // The controller's MSI status, cleared while the link is up (its PHY is powered down with the link).
        let msi = if LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) { 0 } else { rd(DBI + 0x830) };
        if msi != 0 {
            wr(DBI + 0x830, msi);
        }
        true
    }

    fn summary(&self, rep: &mut Vec<u8>) {
        let mut chs = alloc::string::String::new();
        for (ch, &n) in self.per_ch.iter().enumerate() {
            if n != 0 {
                chs.push_str(&alloc::format!(" ch A#{ch}: A#{n}"));
            }
        }
        line(rep, alloc::format!("watched: A#{} frames logged ({}), A#{} DL packets; cp2ap_msg G#{:X} PHONE_ACTIVE {}\n", self.frames, if chs.is_empty() { " none" } else { &chs }, self.packets, rd(CP2AP_MSG), PHONE_ACTIVE.get() as u32));
    }
}

/// After INIT_END, for a diag stage: 90 s of passes, the CP's frames and the DL packets logged as they come (see `Online::step`), then a count per channel.
fn watch_online(rep: &mut Vec<u8>, t0: u64, probe: u8) {
    let mut o = Online::new(t0, probe);
    line(rep, alloc::format!("online: magic G#{:X} mem_access {}, watching 90 s\n", rd(IPC), rd(IPC + 4)));
    while since_us(t0) < 90_000_000 && o.step(rep) {
        us(500);
    }
    o.summary(rep);
}

// ---------------------------------------------------------------------------
// The service: `up` brings the modem to a data call and leaves it running; the kernel's service loop calls `service_poll` every pass; processes holding the `rmnet` object reach the call's packets through `rmnet_call` (process.rs). Phase 1 of the owner's plan (2026-10-29): the modem stays in the kernel until it moves to its own driver process, which will serve `rmnet` with the same requests.

/// The online modem, touched only under the kernel lock (the service loop's `service_poll` takes it; a syscall holds it).
static mut ONLINE: Option<Online> = None;

/// `diag modem up`: the cold bring-up (stages 0-7), START and the handshake with the packet rings, then the service, which registers, sets up the internet call and keeps it. Its log lines go to the flash log from then on.
pub fn up(rep: &mut Vec<u8>) {
    if crate::hw::locked(|| unsafe { (*(&raw const ONLINE)).is_some() }) {
        return line(rep, alloc::format!("modem already up\n"));
    }
    if !survey(rep) {
        return;
    }
    let t0 = now();
    UP_T0.store(t0, core::sync::atomic::Ordering::Relaxed);
    // Each phase's end in ms from here, one line at the end however far it got: where a bring-up's time goes (owner, 2026-11-11: "20 seconds?").
    let mut marks: Vec<(&'static str, u64)> = Vec::new();
    let ok = up_phases(rep, &mut marks);
    let mut s = alloc::string::String::from("bring-up (ms from power-on):");
    for (k, (what, t)) in marks.iter().enumerate() {
        s.push_str(&alloc::format!("{} {what} A#{}", if k == 0 { "" } else { "," }, (t - t0) * 1000 / crate::hw::freq()));
    }
    line(rep, alloc::format!("{s}\n"));
    if !ok {
        return;
    }
    let o = Online::new(now(), SERVICE);
    crate::hw::locked(|| unsafe { *(&raw mut ONLINE) = Some(o) });
    line(rep, alloc::format!("modem up: the service registers and brings up the internet call; `rmnet` serves its packets\n"));
}

/// When the last bring-up began (`up`), for the service's lines that close it: the registration and the data call (`since_up_ms`).
static UP_T0: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Milliseconds since the last bring-up began.
fn since_up_ms() -> u64 {
    since_us(UP_T0.load(core::sync::atomic::Ordering::Relaxed)) / 1000
}

/// `up`'s phases from power-on to the handshake, each one's end marked as it ends; whether all of them went thru.
fn up_phases(rep: &mut Vec<u8>, marks: &mut Vec<(&'static str, u64)>) -> bool {
    // Every bring-up starts from the CP and the link taken down (`off`), whatever ran them before: a cold boot, this driver's last run, or Android before a jump (the killswitch: its CP session and its suspended link are never adopted).
    // `off` leaves the PHY powered down and isolated, and `phy` touches ELBI only once it has powered the PHY up again: ELBI answered in that state on the 8a (its switch off then on, 2026-11-13) and stalled the core in it on husky (2026-12-16, `survey`), as it does over Android's suspended link (the PHY powered down, its isolation released).
    off(rep);
    power_on(rep, false);
    ms(200);
    phy(rep);
    if !link(rep) || !endpoint(rep) {
        return false;
    }
    // The link is this bring-up's own, trained just now: a service that ended with its link suspended (a CP that crashed while idle, a RESTART asked then) left `LINK_DOWN` set, which only `resume` cleared, and `ring_doorbell` would refuse the ROM stage's doorbell, the link cycle's acknowledgement and the handshake's commands, so no bring-up after it could end.
    LINK_DOWN.store(false, core::sync::atomic::Ordering::Relaxed);
    marks.push(("link up", now()));
    rom_boot(rep);
    if rd(BOOT_STAGE) != rom_done() {
        return false;
    }
    marks.push(("CP ROM done", now()));
    if !link_cycle(rep) {
        return false;
    }
    marks.push(("link cycled", now()));
    let mut seq = None;
    download(rep, &mut seq);
    let Some(s) = seq else { return false };
    marks.push(("firmware and NV loaded", now()));
    if !start_and_handshake(rep, s, true, SERVICE) {
        return false;
    }
    marks.push(("INIT_END", now()));
    true
}

/// Whether the service is running (a bring-up got through the handshake).
pub fn online() -> bool {
    crate::hw::locked(|| unsafe { (*(&raw const ONLINE)).is_some() })
}

/// `diag modem down`: the service stopped and the CP powered down.
pub fn down(rep: &mut Vec<u8>) {
    // A service that ends has no serving cell: `cell`'s watchers are told.
    crate::hw::locked(|| unsafe {
        *(&raw mut ONLINE) = None;
        cell_changed(None);
    });
    off(rep);
}

/// The service's doorbell (2026-11-13): counted up by main.rs's interrupt threads (the CP's MSI, its CP2AP_WAKEUP) and by a RESTART asked on `rmnet`; the service loop's wait is on this word, ended also by a preference or a knob changing (the kernel wakes every word waiter then) and by `next_deadline`. Until then the loop looked every millisecond, some 1,100 wakes a second on the 8a in the dark.
pub static RUNG: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The service loop's wait: until `RUNG` moves from `seen` or the next timed action is due.
/// The service's deadline sources due now (`deadlines_due`), and whether a GNSS command's wait is due: for the loop's report.
pub fn deadlines_due() -> (u32, bool) {
    let now = ferros_sys::now();
    crate::hw::locked(|| {
        let s = unsafe { (*(&raw const ONLINE)).as_ref().map_or(0, |o| o.deadlines_due(now)) };
        let g = gnss_due();
        (s, g != 0 && g <= now)
    })
}

pub fn ring_wait(seen: u64) {
    ferros_sys::wait_world(&RUNG, seen, next_deadline());
}

/// When the service's next timed action is due, in counter ticks, 0 for none (nothing timed, or no service): the link down 30 ms after the CP's wakeup line fell with nothing to send (Android's cp2ap_suspend_work), the registration asked (every 5 s until the data stack is home, then the 64 s backstop), the data call set up again after a refusal, the radio back on half a second after a re-register's off, and while the screen is on the signal asked every 2 s and the tracks published every 2 s. Nothing else is timed: the CP's frames and packets ring the MSI, its wish for the link CP2AP_WAKEUP, the screen and the knobs the kernel's word wake.
pub fn next_deadline() -> u64 {
    crate::hw::locked(|| {
        let s = unsafe { (*(&raw const ONLINE)).as_ref().map_or(0, |o| o.next_deadline()) };
        // A GNSS command's 2 s as well, the earlier of the two (0 is none).
        // The eUICC's exchange as well (`euicc_due`).
        let mut due = s;
        for d in [gnss_due(), euicc_due()] {
            // WHY the min: the wait ends at the earliest of the deadlines there are; 0 is none.
            if d != 0 && (due == 0 || d < due) {
                due = d;
            }
        }
        due
    })
}

/// The CP's MSI line re-armed: block 0's vectors (the CP's four) enabled and unmasked, its status cleared (write 1 to clear), so the next MSI raises SPI 416 again (pcie-exynos-rc.c, separated MSI: block k on SPI 416 + k). Not while the link is down: the controller's PHY is off with it, and no MSI can come (CP2AP_WAKEUP says when it wants the link back). True when armed.
pub fn msi_arm() -> bool {
    if LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    wr(DBI + 0x828, rd(DBI + 0x828) | 0xF);
    wr(DBI + 0x82C, rd(DBI + 0x82C) & !0xF);
    let s = rd(DBI + 0x830);
    if s != 0 {
        wr(DBI + 0x830, s);
    }
    true
}

/// CP2AP_WAKEUP's external-interrupt words: ECON, EMASK, EPEND.
/// husky and akita: gpa6's in gpio-alive (pinctrl-gs.c zuma_pin_alive: gpa6's EINT offset G#14; the wakeup block's ECON G#700, EMASK G#900, EPEND G#A00).
/// komodo: gpa5's in the far alive block (zumapro: EINT offset 0), which the kernel reaches for this driver (hw.rs `line_bank`).
fn wake_words() -> [usize; 3] {
    let base = if ferros_sys::komodo() { K_GPA5 } else { GPIO_ALIVE + 0x14 };
    [base + 0x700, base + 0x900, base + 0xA00]
}

/// CP2AP_WAKEUP (husky's gpa6-5, komodo's gpa5-1) as an external interrupt on both edges (ECON type 4), so a rise (the CP wants the link) and a fall (its idle) each raise its line (SPI 35, komodo's 61). The pin's function G#F (EINT); its data word still reads the level (`Pad::get`). Once, before the first wait.
pub fn wakeup_setup() {
    let p = CP2AP_WAKEUP.at().1;
    let [econ, emask, _] = wake_words();
    CP2AP_WAKEUP.func(0xF);
    wr(econ, rd(econ) & !(0x7 << (4 * p)) | 4 << (4 * p));
    wakeup_arm();
    wr(emask, rd(emask) & !(1 << p));
}

/// CP2AP_WAKEUP's pending edge cleared (write 1 to clear), before its line is acked.
pub fn wakeup_arm() {
    wr(wake_words()[2], 1 << CP2AP_WAKEUP.at().1);
}

/// `rmnet` WATCH (op 9), the IP stack's doorbell (2026-11-13): one held ask, answered [1] once DL packets wait or the call's state differs from what the last answer saw, [0] when a newer ask replaces it. Until then the stack asked RECV every idle millisecond while the call was up and INFO every second while it was not.
static mut WATCH: Option<[u8; 32]> = None;
/// The call's state as the watcher last heard it (`call_sig`).
static mut WATCH_SIG: u64 = 0;

/// The call's state in one word: 0 no call (or no service), else its cid, PDP type, MTU and addresses folded (FNV-1a), so any change the stack must re-read INFO for moves it.
fn call_sig(o: Option<&Online>) -> u64 {
    let Some(c) = o.and_then(|o| o.call) else { return 0 };
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for b in [c.cid, c.pdp].iter().chain(c.mtu.to_be_bytes().iter()).chain(c.v4.iter()).chain(c.v6.iter()).chain(c.dns4.iter()).chain(c.dns6.iter()) {
        h = (h ^ *b as u64).wrapping_mul(0x100_0000_01B3);
    }
    h | 1
}

/// The held WATCH answered when there is something for it; called under the lock.
fn watch_answer_locked() {
    let o = unsafe { (*(&raw const ONLINE)).as_ref() };
    let sig = call_sig(o);
    let ready = o.is_some_and(|o| !o.dl.is_empty()) || sig != unsafe { WATCH_SIG };
    if ready {
        if let Some(t) = unsafe { (*(&raw mut WATCH)).take() } {
            unsafe { WATCH_SIG = sig };
            ferros_sys::reply(&t, &[1]);
        }
    }
}

/// After each service pass (main.rs): the held WATCH answered if packets wait or the call changed.
pub fn watch_poke() {
    crate::hw::locked(watch_answer_locked);
    crate::hw::locked(gnss_expire_locked);
    crate::hw::locked(euicc_expire_locked);
}

/// One service pass, from the kernel's service loop (not under the kernel lock; it takes it). Its log lines go to the flash log; a CP that gave up ends the service.
pub fn service_poll() {
    let mut rep = Vec::new();
    let alive = crate::hw::locked(|| unsafe { (*(&raw mut ONLINE)).as_mut().map(|o| o.step(&mut rep)) });
    if alive == Some(false) {
        crate::hw::locked(|| unsafe {
            *(&raw mut ONLINE) = None;
            cell_changed(None);
        });
        rep.extend_from_slice(b"modem service ended\n");
    }
    for l in rep.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
        if let Ok(t) = core::str::from_utf8(l) {
            crate::hw::log(t);
        }
    }
}

/// `diag modem state`: the service's registration, call and packet counts (never the addresses).
pub fn state(rep: &mut Vec<u8>) {
    crate::hw::locked(|| unsafe {
        match (*(&raw const ONLINE)).as_ref() {
            None => line(rep, alloc::format!("modem service not running\n")),
            Some(o) => {
                let reg = |k: usize| o.reg_last[k].map(|s| hexs(&|i| s[i as usize], 4)).unwrap_or_else(|| alloc::string::String::from("unknown"));
                line(rep, alloc::format!("up A#{} s; PS registration ch A#245 {}, ch A#246 {}\n", since_us(o.t0) / 1_000_000, reg(0), reg(1)));
                let sim = |k: usize| o.sim[k].map_or(alloc::string::String::from("not answered"), |(c, a)| alloc::format!("card G#{c:X}, A#{a} applications"));
                line(rep, alloc::format!("SIM status ch A#245 {}, ch A#246 {}\n", sim(0), sim(1)));
                line(rep, alloc::format!("lines: AP2CP_WAKEUP {} CP2AP_WAKEUP {} AP_ACTIVE {} PHONE_ACTIVE {}; link acknowledgements sent A#{}, link suspends A#{}, link down now {}, doorbells refused (the link not carrying them) A#{}, sends the CP's wakeup line left unanswered A#{}\n", AP2CP_WAKEUP.get() as u8, CP2AP_WAKEUP.get() as u8, AP_ACTIVE.get() as u8, PHONE_ACTIVE.get() as u8, o.link_acks, o.suspends, LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) as u8, DOORBELLS_REFUSED.load(core::sync::atomic::Ordering::Relaxed), WAKES_UNANSWERED.load(core::sync::atomic::Ordering::Relaxed)));
                if !LINK_DOWN.load(core::sync::atomic::Ordering::Relaxed) {
                    line(rep, alloc::format!("link: ltssm G#{:X}, RC link control/status G#{:X}, msi status G#{:X}\n", rd(ELBI + 0x2C8), rd(DBI + 0x80), rd(DBI + 0x830)));
                }
                match o.call {
                    Some(c) => line(rep, alloc::format!("data call cid G#{:X} on rmnet ch A#{}, PDP type A#{}, MTU A#{}, IPv4 {}, IPv6 {}\n", c.cid, CH_PDP_0 + c.cid - 1, c.pdp, c.mtu, ["no", "yes"][(c.v4 != [0; 4]) as usize], ["no", "yes"][(c.v6 != [0; 16]) as usize])),
                    None => line(rep, alloc::format!("no data call yet\n")),
                }
                line(rep, alloc::format!("DL packets A#{} (queued A#{}, dropped A#{}, malformed A#{}); UL sent A#{}, refused full A#{}\n", o.packets, o.dl.len(), o.dl_dropped, o.dl_bad, o.ul_sent, o.ul_full));
                let mut s = alloc::string::String::new();
                for q in 0..2usize {
                    let e = PP_UL_INFO + 8 + 20 * q;
                    s.push_str(&alloc::format!(" UL{q} A#{}/A#{}", rd(e + 12), rd(e + 16)));
                }
                for q in 0..PP_QUEUES {
                    s.push_str(&alloc::format!(" DL{q} A#{}/A#{}", rd(pp_qinfo(q) + 12), rd(pp_qinfo(q) + 16)));
                }
                line(rep, alloc::format!("queues (fore/rear):{s}\n"));
                let mut chs = alloc::string::String::new();
                for (ch, &n) in o.per_ch.iter().enumerate() {
                    if n != 0 {
                        chs.push_str(&alloc::format!(" ch A#{ch}: A#{n}"));
                    }
                }
                line(rep, alloc::format!("ring frames by channel:{chs}\n"));
            }
        }
    });
}

/// A packet's shape for the log, never the line's own address: IP version and lengths, protocol, the far end (the destination of a packet going up, `down` false; the source of one coming down), UDP ports, and whether the header and transport checksums verify.
fn ul_shape(p: &[u8], down: bool) -> alloc::string::String {
    let fold = |mut s: u32| {
        while s >> 16 != 0 {
            s = (s & 0xFFFF) + (s >> 16);
        }
        s
    };
    let sum = |b: &[u8]| b.chunks(2).map(|c| (c[0] as u32) << 8 | *c.get(1).unwrap_or(&0) as u32).sum::<u32>();
    match p.first().map(|b| b >> 4) {
        Some(6) if p.len() >= 48 => {
            let plen = u16::from_be_bytes([p[4], p[5]]) as usize;
            let body = &p[40..(40 + plen).min(p.len())];
            let ck = fold(sum(&p[8..40]) + plen as u32 + p[6] as u32 + sum(body));
            alloc::format!("IPv6 len A#{} payload A#{} next A#{} hop A#{} {} {} ports A#{}->A#{} checksum {}", p.len(), plen, p[6], p[7], ["to", "from"][down as usize], hexs(&|i| p[if down { 8 } else { 24 } + i as usize], 16), u16::from_be_bytes([p[40], p[41]]), u16::from_be_bytes([p[42], p[43]]), if ck == 0xFFFF { "ok" } else { "BAD" })
        }
        Some(4) if p.len() >= 28 => {
            let hdr = fold(sum(&p[..20]));
            alloc::format!("IPv4 len A#{} total A#{} proto A#{} ttl A#{} {} A#{}.{}.{}.{} ports A#{}->A#{} header {}", p.len(), u16::from_be_bytes([p[2], p[3]]), p[9], p[8], ["to", "from"][down as usize], p[if down { 12 } else { 16 }], p[if down { 13 } else { 17 }], p[if down { 14 } else { 18 }], p[if down { 15 } else { 19 }], u16::from_be_bytes([p[20], p[21]]), u16::from_be_bytes([p[22], p[23]]), if hdr == 0xFFFF { "ok" } else { "BAD" })
        }
        v => alloc::format!("first nibble {v:?}, len A#{}", p.len()),
    }
}

/// The `rmnet` object (process.rs SYS_CALL, under the kernel lock): the data call's IP packets for a process. Requests (first byte):
/// - 1 SEND: an IP packet → [0] sent, [1] the UL queue is full (retry), [2] no data call, [3] bad request (empty, or longer than a UL buffer).
/// - 2 RECV: → the oldest DL packet of the call, or nothing (length 0).
/// - 3 INFO: → flags (bit 0 the call is up, bit 1 it has IPv4, bit 2 IPv6), MTU (u16 BE), IPv4 address (4), IPv6 address (16), the first DNS server's IPv4 (4) and IPv6 (16) — 43 bytes.
/// - 9 WATCH: held until DL packets wait or the call's state changes (`WATCH`) → [1]; [0] when a newer WATCH replaces it.
/// - G#10 GNSS command (the 8a): the bytes after the op to the CP on gnss_boot (channel 240) → the CP's answer, held until it comes, empty after 2 s or when not up (`gnss_command`).
/// - G#12 eUICC command (WATEO.md step 1): the bytes after the op are one ES10 command for the eSIM chip's ISD-R → [0][sw1][sw2][the chip's answer], held until it comes, or one status byte: [1] the service is not up or a message did not go, [2] the CP refused one (its error u16 LE and the message's id u16 LE follow), [3] no answer in time, [4] another command is under way, [5] an empty command, [6] an answer that does not read (`euicc_command`).
/// - G#13 the same on the second stack; G#14 and G#15 the same on the first and the second with the channel kept open after, for a session's next command (a profile download); G#16 and G#17 that kept channel closed → [0], [1] or [4] (`euicc_close`).
/// - G#18 and G#19 the network of the first or the second stack: chosen by hand with its code after the op, left to the CP with nothing after it (`net_select`).
/// - G#11 GNSS write: `offset u32` then bytes into GNSS_FW (the `modem-gnss` window at slot 26) → [0], [1] without the window, [3] past it (`gnss_write`).
/// Returns the reply, or None for a held WATCH (its token kept; the caller does not reply).
pub fn rmnet_call(req: &[u8], tok: &[u8; 32]) -> Option<Vec<u8>> {
    // STATE and DOWN take the lock themselves; RESTART only asks the main thread; the rest touch the call under it.
    match req.first() {
        // WATCH: answered now when packets wait or the call changed since the last answer, else held (None: the caller does not reply) until a service pass finds either (`watch_poke`); an older ask still held is let go with [0].
        Some(9) => crate::hw::locked(|| {
            if let Some(t) = unsafe { (*(&raw mut WATCH)).replace(*tok) } {
                ferros_sys::reply(&t, &[0]);
            }
            watch_answer_locked();
            None
        }),
        Some(4) => {
            let mut r = Vec::new();
            state(&mut r);
            Some(r)
        }
        // GNSS (the 8a, GPS.md "The core is the CP's"): G#10 a command on gnss_boot, held for the CP's answer; G#11 bytes into GNSS_FW.
        Some(0x10) => crate::hw::locked(|| gnss_command(req, tok)),
        Some(0x11) => Some(crate::hw::locked(|| gnss_write(req))),
        // The eUICC (WATEO.md step 1): G#12 one ES10 command to the chip's ISD-R, held for its answer.
        Some(0x12..=0x15) => crate::hw::locked(|| euicc_command(req, tok)),
        // G#16 and G#17: the channel a session kept open on the first or the second stack, closed.
        Some(0x16 | 0x17) => Some(crate::hw::locked(|| euicc_close(req[0] == 0x17))),
        // G#18 and G#19: the network chosen by hand, or left to the CP, on the first or the second stack.
        Some(0x18 | 0x19) => Some(crate::hw::locked(|| net_select(req))),
        // DOWN: one shot (owner, 2026-11-08): this process ends with no teardown of its own; the CP stays as it was (the modem has no kernel power switch yet; the `off` mode powers it down on purpose).
        Some(5) => ferros_sys::exit(0),
        Some(7) => {
            RESTART.store(true, core::sync::atomic::Ordering::Relaxed);
            // The service loop woken: it waits on its doorbell, not the clock.
            RUNG.fetch_add(1, core::sync::atomic::Ordering::Release);
            ferros_sys::wake(&RUNG, 1);
            Some(alloc::vec![0])
        }
        _ => Some(crate::hw::locked(|| rmnet_locked(req))),
    }
}

/// RESTART (rmnet 7) asked: the main thread powers the CP down and brings it up again.
pub static RESTART: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn rmnet_locked(req: &[u8]) -> Vec<u8> {
    let o = unsafe { (*(&raw mut ONLINE)).as_mut() };
    match (req.first(), o) {
        (Some(1), o) => {
            let Some(o) = o else { return alloc::vec![2] };
            let Some(ch) = o.call_ch() else { return alloc::vec![2] };
            let pkt = &req[1..];
            // The process's input: an empty packet or one longer than a UL buffer is refused, never written past the buffer.
            if pkt.is_empty() || pkt.len() > PP_UL_PKT[PP_UL_NORM as usize] as usize {
                return alloc::vec![3];
            }
            if o.ul_log > 0 {
                o.ul_log -= 1;
                crate::hw::log(&alloc::format!("t={} ms: UL {}", since_us(o.t0) / 1000, ul_shape(pkt, false)));
            }
            match pktproc_ul_send(ch, pkt) {
                Ok(()) => {
                    o.ul_sent += 1;
                    alloc::vec![0]
                }
                Err(_) => {
                    o.ul_full += 1;
                    alloc::vec![1]
                }
            }
        }
        (Some(2), Some(o)) => o.dl.pop_front().unwrap_or_default(),
        (Some(2), None) => Vec::new(),
        (Some(8), Some(o)) => {
            // TRACE: the next n packets each way (default 16) logged by shape — the far end, ports, checksums, never the line's own address.
            let n = req.get(1).copied().unwrap_or(16) as u32;
            o.ul_log = n;
            o.dl_log = n;
            alloc::vec![0]
        }
        (Some(6), Some(o)) => {
            // RESET: the call deactivated (SIT_DEACT_DATA_CALL: call id, reason 0, as Android's RIL sends it); the CP's list indication then shows it gone and the service sets it up again.
            let Some(c) = o.call else { return alloc::vec![2] };
            match sit_request(&mut o.link, CH_FMT0 + 1, 0x0601, &[c.cid, 0]) {
                Ok(_) => alloc::vec![0],
                Err(_) => alloc::vec![1],
            }
        }
        (Some(3), o) => {
            let mut r = alloc::vec![0u8; 43];
            if let Some(c) = o.and_then(|o| o.call) {
                r[0] = 1 | ((c.v4 != [0; 4]) as u8) << 1 | ((c.v6 != [0; 16]) as u8) << 2;
                r[1..3].copy_from_slice(&c.mtu.to_be_bytes());
                r[3..7].copy_from_slice(&c.v4);
                r[7..23].copy_from_slice(&c.v6);
                r[23..27].copy_from_slice(&c.dns4);
                r[27..43].copy_from_slice(&c.dns6);
            }
            r
        }
        _ => alloc::vec![3],
    }
}

// The 8a's GNSS core (docs/GPS.md "The core is the CP's"): the KEPLER is a core of this modem, and the CP powers it, resets it and loads its firmware when the AP asks on SIT channel 240 (cpif's `gnss_boot` io device, IPC_RAW: the RAW rings), as gnssd does thru /dev/gnss_boot.
// The driver passes the GPS driver's commands thru and copies the images into cp_rmem's GNSS_FW for it (rmnet ops G#10 and G#11); the order and the bytes are the GPS driver's (payloads/gnss_kepler, from gnssd's trace).

/// `EXYNOS_CH_ID_GNSS_BOOT`.
const CH_GNSS_BOOT: u8 = 240;
// ---------------------------------------------------------------------------
// The eUICC (docs/WATEO.md "Step 1, measured"): one ES10 command to the eSIM chip's ISD-R and its answer, over three SIT messages on the first stack's RIL channel (245, where Android's LPA sent every one of them, capture of 2026-12-02): a logical channel opened on the ISD-R, the command in STORE DATA APDUs of at most 255 bytes, the channel closed.
// The layouts are the capture's, read again 2026-12-14: after the 12-byte RCM header (a response's error is the u16 at its bytes 10 and 11), OPEN's request is [aid length u8][the AID][0] and its response [channel u32][sw1][sw2][length u16][the select response, in a field of 256]; TRANSMIT's request is [channel u32][cla u32][ins u32][p1 u32][p2 u32][p3 u32][length u16][the data][as many zeros again] (38 + 2 × p3 bytes on every one of the 14 captured) and its response [sw1][sw2][length u16][the data]; CLOSE's request is [channel u32].
// Nothing of a command or an answer is logged: an answer can carry the EID or an ICCID.

const SIT_SIM_OPEN_CHANNEL: u16 = 0x0247;
const SIT_SIM_TRANSMIT_APDU_CHANNEL: u16 = 0x020F;
const SIT_SIM_CLOSE_CHANNEL: u16 = 0x020E;
/// The ISD-R's application id (SGP.22 section 2.2.3), which ES10 commands are sent to.
const ISD_R: [u8; 16] = [0xA0, 0x00, 0x00, 0x05, 0x59, 0x10, 0x10, 0xFF, 0xFF, 0xFF, 0xFF, 0x89, 0x00, 0x00, 0x01, 0x00];
/// The most data one APDU carries (its length is one byte).
const APDU_DATA: usize = 255;
/// How long the CP has to answer one of the exchange's messages (2^3 s): a real deadline, since a CP that never answers would hold the caller's call for good. Android's LPA saw each answered within a second.
const EUICC_WAIT_SHIFT: u32 = 3;

/// The eUICC's exchange under way: the caller's token, the RIL channel it runs on, the command and how much of it has gone, the next chunk's number, the channel once open, the message awaited (id, token), the chip's answer so far with its last status words, when the awaited message is given up, and what the caller is told once the channel is closed.
struct Euicc {
    tok: [u8; 32],
    ch: u8,
    cmd: Vec<u8>,
    sent: usize,
    chunk: u32,
    channel: Option<u32>,
    wait: (u16, u32),
    answer: Vec<u8>,
    sw: [u8; 2],
    due: u64,
    end: Vec<u8>,
    /// An answer coming in several frames: its RIL header and the parameters so far.
    part: Option<([u8; 12], Vec<u8>)>,
    /// The channel stays open after this command, for the session's next one (ops G#14 and G#15).
    keep: bool,
}

static mut EUICC: Option<Euicc> = None;
/// The channel a session keeps open on the ISD-R, per stack (ops G#14 and G#15): a profile download is one conversation with the chip, the server's authentication, the download's preparation and the package's pieces each building on the one before, and Android's client held one channel open thru all of it (its log of 2026-12-27: channel 1 from the challenge to the last piece).
static mut EUICC_KEPT: [Option<u32>; 2] = [None; 2];

/// The first frame of an answer in several: kept when it answers the message the exchange waits on, on its stack.
fn euicc_first(ch: u8, h: &[u8; 12], body: Vec<u8>) {
    let (id, tok) = (u16::from_le_bytes([h[2], h[3]]), u32::from_le_bytes([h[6], h[7], h[8], h[9]]));
    if let Some(e) = unsafe { &mut *(&raw mut EUICC) }.as_mut().filter(|e| e.ch == ch && e.wait == (id, tok)) {
        e.part = Some((*h, body));
    }
}

/// A later piece of a RIL message on stack `ch`: joined to the eUICC's answer when one is being kept; the header and the parameters whole when `last`.
fn euicc_piece(ch: u8, bytes: &[u8], last: bool) -> Option<([u8; 12], Vec<u8>)> {
    let e = unsafe { &mut *(&raw mut EUICC) }.as_mut().filter(|e| e.ch == ch)?;
    e.part.as_mut()?.1.extend_from_slice(bytes);
    if last { e.part.take() } else { None }
}

/// rmnet G#12 (under the lock): the exchange begun with the channel's open. None: held, answered by `euicc_answer` or `euicc_expire_locked`.
fn euicc_command(req: &[u8], tok: &[u8; 32]) -> Option<Vec<u8>> {
    let Some(o) = (unsafe { (*(&raw mut ONLINE)).as_mut() }) else { return Some(alloc::vec![1]) };
    if unsafe { (*(&raw const EUICC)).is_some() } {
        return Some(alloc::vec![4]);
    }
    // The stack: G#12 and G#14 the first (channel 245, where Android's LPA spoke), G#13 and G#15 the second (246, where the chip answers under ferros on husky).
    let ch = if req[0] & 1 == 1 { CH_FMT0 + 1 } else { CH_FMT0 };
    let keep = req[0] >= 0x14;
    let cmd = req[1..].to_vec();
    if cmd.is_empty() {
        return Some(alloc::vec![5]);
    }
    let mut e = Euicc { tok: *tok, ch, cmd, sent: 0, chunk: 0, channel: None, wait: (0, 0), answer: Vec::new(), sw: [0; 2], due: euicc_deadline(), end: Vec::new(), part: None, keep };
    // A session's channel already open: the command goes on it at once.
    let kept = if keep { unsafe { (*(&raw const EUICC_KEPT))[(ch - CH_FMT0) as usize] } } else { None };
    if let Some(channel) = kept {
        e.channel = Some(channel);
        let Ok(t) = euicc_chunk(&mut o.link, &mut e, channel) else { return Some(alloc::vec![1]) };
        e.wait = (SIT_SIM_TRANSMIT_APDU_CHANNEL, t);
    } else {
        let mut p = alloc::vec![ISD_R.len() as u8];
        p.extend_from_slice(&ISD_R);
        p.push(0);
        let Ok(t) = sit_request(&mut o.link, ch, SIT_SIM_OPEN_CHANNEL, &p) else { return Some(alloc::vec![1]) };
        e.wait = (SIT_SIM_OPEN_CHANNEL, t);
    }
    unsafe { *(&raw mut EUICC) = Some(e) };
    // The service loop woken, so its wait takes the new deadline.
    RUNG.fetch_add(1, core::sync::atomic::Ordering::Release);
    ferros_sys::wake(&RUNG, 1);
    None
}

/// rmnet G#18 and G#19 (under the lock): the network a stack registers on (G#18 the first stack, G#19 the second). With the network's code after the op (five or six ASCII digits, MCC then MNC) it is chosen by hand; with nothing after the op the choice goes back to the CP. [0] sent, [1] the service is not up or the message did not go, [3] not a code.
/// As komodo's Android sent them (the frames of 2027-01-01): SIT_SET_NET_MANUAL G#0705 with `0E 00 00 00` and the code in six bytes, SIT_SET_NET_AUTO G#0704 with no parameters. The CP's answer is said by the service loop (error 2 for a network the line may not take), and the registration's change after it.
fn net_select(req: &[u8]) -> Vec<u8> {
    let Some(o) = (unsafe { (*(&raw mut ONLINE)).as_mut() }) else { return alloc::vec![1] };
    let ch = CH_FMT0 + (req[0] == 0x19) as u8;
    let code = &req[1..];
    let sent = if code.is_empty() {
        sit_request(&mut o.link, ch, SIT_SET_NET_AUTO, &[])
    } else {
        // WHY the test: the code is a caller's input, and the message has six bytes for it; anything else is refused, never cut to fit.
        if !matches!(code.len(), 5 | 6) || !code.iter().all(u8::is_ascii_digit) {
            return alloc::vec![3];
        }
        let mut p = [0u8; 10];
        p[0] = 0x0E;
        p[4..4 + code.len()].copy_from_slice(code);
        sit_request(&mut o.link, ch, SIT_SET_NET_MANUAL, &p)
    };
    match sent {
        Ok(_) => alloc::vec![0],
        Err(_) => alloc::vec![1],
    }
}

/// rmnet G#16 and G#17 (under the lock): a session's kept channel closed. [0] closed or none was open, [1] the service is not up or the message did not go, [4] a command is under way.
fn euicc_close(second: bool) -> Vec<u8> {
    let Some(o) = (unsafe { (*(&raw mut ONLINE)).as_mut() }) else { return alloc::vec![1] };
    if unsafe { (*(&raw const EUICC)).is_some() } {
        return alloc::vec![4];
    }
    let Some(channel) = (unsafe { (*(&raw mut EUICC_KEPT))[second as usize].take() }) else { return alloc::vec![0] };
    // The CP's answer to the close finds no exchange waiting and is passed by (`euicc_answer`).
    match sit_request(&mut o.link, CH_FMT0 + second as u8, SIT_SIM_CLOSE_CHANNEL, &channel.to_le_bytes()) {
        Ok(_) => alloc::vec![0],
        Err(_) => alloc::vec![1],
    }
}

fn euicc_deadline() -> u64 {
    crate::hw::now() + (crate::hw::freq() << EUICC_WAIT_SHIFT)
}

/// The next chunk of the command as a STORE DATA APDU on the open channel (SGP.22 section 5.7.2: class G#80 with the channel in its low bits, instruction G#E2, p1 G#11 for a chunk with more after it and G#91 for the last, p2 the chunk's number).
fn euicc_chunk(link: &mut SitLink, e: &mut Euicc, channel: u32) -> Result<u32, alloc::string::String> {
    // WHY the min: a chunk is what is left of the command or a whole APDU's data, whichever is less.
    let n = (e.cmd.len() - e.sent).min(APDU_DATA);
    let last = e.sent + n == e.cmd.len();
    let mut p = Vec::with_capacity(38 + 2 * n);
    // The class byte names the channel (ISO 7816-4 section 5.4.1): channels 0 to 3 in its two low bits, 4 to 19 in the four low bits of the further class G#C0.
    let cla = if channel < 4 { 0x80 | channel } else { 0xC0 | (channel - 4) };
    for w in [channel, cla, 0xE2, if last { 0x91 } else { 0x11 }, e.chunk, n as u32] {
        p.extend_from_slice(&w.to_le_bytes());
    }
    p.extend_from_slice(&(n as u16).to_le_bytes());
    p.extend_from_slice(&e.cmd[e.sent..e.sent + n]);
    p.resize(26 + 2 * n, 0);
    let t = sit_request(link, e.ch, SIT_SIM_TRANSMIT_APDU_CHANNEL, &p)?;
    e.sent += n;
    e.chunk += 1;
    Ok(t)
}

/// A response to one of the exchange's messages (`h` its RCM header, `body` its parameters), under the lock: the next message sent, or the caller answered once the channel is closed.
/// Every length here is the CP's and is checked against what came before it is used.
fn euicc_answer(rep: &mut Vec<u8>, t_ms: u64, link: &mut SitLink, ch: u8, h: &[u8; 12], body: &[u8]) {
    let (id, tok, err) = (u16::from_le_bytes([h[2], h[3]]), u32::from_le_bytes([h[6], h[7], h[8], h[9]]), u16::from_le_bytes([h[10], h[11]]));
    let slot = unsafe { &mut *(&raw mut EUICC) };
    let Some(e) = slot.as_mut().filter(|e| e.ch == ch && e.wait == (id, tok)) else {
        // An answer no exchange takes, said with what was awaited: measured 2026-12-31 (komodo), a profile list went unanswered and nothing told an answer never sent from one passed by here.
        let awaited = slot.as_ref().map(|e| (e.ch, e.wait.0, e.wait.1));
        line(rep, alloc::format!("t={t_ms} ms: eUICC: ch A#{ch}: an answer passed by: G#{id:04X} token A#{tok}, CP error A#{err}, A#{} parameter bytes; awaited (stack, message, token) {awaited:?}\n", body.len()));
        return;
    };
    // What the caller is told when this message ends the exchange's useful part; the channel is closed first when one is open.
    let mut end: Option<Vec<u8>> = None;
    if err != 0 {
        // What the card is now, for the log (`sim`): a refused open is most often a card that is not there or not up.
        let _ = sit_request(link, ch, SIT_GET_SIM_STATUS, &[]);
        let mut r = alloc::vec![2];
        r.extend_from_slice(&err.to_le_bytes());
        r.extend_from_slice(&id.to_le_bytes());
        end = Some(r);
    }
    match id {
        SIT_SIM_OPEN_CHANNEL if end.is_none() => {
            if body.len() < 8 {
                end = Some(alloc::vec![6]);
            } else {
                let channel = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
                e.channel = Some(channel);
                if body[4] != 0x90 {
                    // The select refused by the chip: its status words to the caller, no command sent.
                    e.sw = [body[4], body[5]];
                    end = Some(alloc::vec![0, body[4], body[5]]);
                } else {
                    match euicc_chunk(link, e, channel) {
                        Ok(t) => (e.wait, e.due) = ((SIT_SIM_TRANSMIT_APDU_CHANNEL, t), euicc_deadline()),
                        Err(_) => end = Some(alloc::vec![1]),
                    }
                }
            }
        }
        SIT_SIM_TRANSMIT_APDU_CHANNEL if end.is_none() => {
            let n = if body.len() >= 4 { u16::from_le_bytes([body[2], body[3]]) as usize } else { usize::MAX };
            if body.len() < 4 || n > body.len() - 4 {
                // The shape of what did not read, never the chip's bytes: the RIL header's own length word, the frame's parameter bytes, and the answer's status and length words.
                line(rep, alloc::format!("t={t_ms} ms: eUICC: an answer that does not read: RIL length word A#{}, A#{} parameter bytes in the frame, its first four G#{:02X?}\n", u16::from_le_bytes([h[4], h[5]]), body.len(), &body[..body.len().min(4)]));
                end = Some(alloc::vec![6]);
            } else {
                e.sw = [body[0], body[1]];
                e.answer.extend_from_slice(&body[4..4 + n]);
                // A chunk the chip did not take ends the command there, its status words the caller's.
                if e.sent < e.cmd.len() && body[0] == 0x90 {
                    match e.channel.map(|c| euicc_chunk(link, e, c)) {
                        Some(Ok(t)) => (e.wait, e.due) = ((SIT_SIM_TRANSMIT_APDU_CHANNEL, t), euicc_deadline()),
                        _ => end = Some(alloc::vec![1]),
                    }
                } else {
                    let mut r = alloc::vec![0, e.sw[0], e.sw[1]];
                    r.extend_from_slice(&e.answer);
                    end = Some(r);
                }
            }
        }
        // The close answered, with an error or without: the caller has what the exchange came to.
        SIT_SIM_CLOSE_CHANNEL => {
            let e = slot.take().expect("the exchange was matched above");
            line(rep, alloc::format!("t={t_ms} ms: eUICC: ch A#{ch}: a command of A#{} bytes in A#{} APDUs, answered A#{} bytes, status G#{:02X}{:02X}, caller told G#{:02X}\n", e.cmd.len(), e.chunk, e.answer.len(), e.sw[0], e.sw[1], e.end.first().copied().unwrap_or(0xFF)));
            ferros_sys::reply(&e.tok, &e.end);
            return;
        }
        _ => {}
    }
    let Some(end) = end else { return };
    // The channel closed before the caller is answered, so the next command finds none left open; with no channel (the open itself failed) the caller is answered now.
    // A session's command that the chip answered leaves its channel open for the next; any other end closes it and the session's with it.
    let k = (ch - CH_FMT0) as usize;
    if e.keep && end[0] == 0 && end.len() >= 3 && end[1] == 0x90 {
        unsafe { (*(&raw mut EUICC_KEPT))[k] = e.channel };
        let e = slot.take().expect("the exchange was matched above");
        line(rep, alloc::format!("t={t_ms} ms: eUICC: ch A#{ch}: a session's command of A#{} bytes in A#{} APDUs, answered A#{} bytes, status G#{:02X}{:02X}, the channel kept\n", e.cmd.len(), e.chunk, e.answer.len(), e.sw[0], e.sw[1]));
        ferros_sys::reply(&e.tok, &end);
        return;
    }
    if e.keep {
        unsafe { (*(&raw mut EUICC_KEPT))[k] = None };
    }
    let closing = e.channel.and_then(|c| sit_request(link, ch, SIT_SIM_CLOSE_CHANNEL, &c.to_le_bytes()).ok());
    match closing {
        Some(t) => {
            e.end = end;
            (e.wait, e.due) = ((SIT_SIM_CLOSE_CHANNEL, t), euicc_deadline());
        }
        None => {
            let e = slot.take().expect("the exchange was matched above");
            line(rep, alloc::format!("t={t_ms} ms: eUICC: ch A#{ch}: ended with no channel to close (CP error A#{err} on G#{id:04X}), caller told G#{:02X}\n", end[0]));
            ferros_sys::reply(&e.tok, &end);
        }
    }
}

/// The exchange given up when the CP did not answer the awaited message in time: the caller told [3], or what the exchange had come to when only the close went unanswered. Under the lock.
fn euicc_expire_locked() {
    let slot = unsafe { &mut *(&raw mut EUICC) };
    if slot.as_ref().is_some_and(|e| crate::hw::now() > e.due) {
        let e = slot.take().expect("checked above");
        crate::hw::log(&alloc::format!("modem: eUICC: no answer to G#{:04X} in time (A#{} of A#{} bytes sent)", e.wait.0, e.sent, e.cmd.len()));
        // The channel the exchange had open is closed, and a session's kept one forgotten: measured 2026-12-31 (komodo), the open after an unanswered command was refused (CP error 2) with the channel left open.
        // The close's own answer finds no exchange and is passed by (`euicc_answer`).
        if e.wait.0 != SIT_SIM_CLOSE_CHANNEL {
            if let (Some(c), Some(o)) = (e.channel, unsafe { (*(&raw mut ONLINE)).as_mut() }) {
                unsafe { (*(&raw mut EUICC_KEPT))[(e.ch - CH_FMT0) as usize] = None };
                if let Err(err) = sit_request(&mut o.link, e.ch, SIT_SIM_CLOSE_CHANNEL, &c.to_le_bytes()) {
                    crate::hw::log(&alloc::format!("modem: eUICC: the close after the unanswered message did not go: {err}"));
                }
            }
        }
        ferros_sys::reply(&e.tok, if e.end.is_empty() { &[3] } else { &e.end });
    }
}

/// When the exchange's awaited message is given up, 0 for none.
fn euicc_due() -> u64 {
    unsafe { (*(&raw const EUICC)).as_ref().map_or(0, |e| e.due + 1) }
}

/// The `modem-gnss` window's grant slot (GNSS_FW, G#EAC0_0000, 4 MiB): after `cell` (25) on a hand spawn; under init the kernel hands it as the slot after the driver's vault scope, which is 26 too (process.rs SYS_SPAWN, akita and komodo).
const S_GNSS: u64 = 26;
const GNSS_FW: u64 = 0xEAC0_0000;
const GNSS_FW_LEN: u64 = 1 << 22;
type GnssFw = ferros_sys::Handle<{ S_GNSS }>;
/// A GNSS command waiting for the CP's answer: the caller's token, and when it is given up (2 s, gnssd's own wait in `pcie_send_message`): answered empty then.
static mut GNSS_WAIT: Option<([u8; 32], u64)> = None;

/// rmnet G#10: the command after the op byte to the CP on channel 240; the reply is the CP's answer on that channel (held until it comes), empty when the service is not up, the send failed, or 2 s passed. A newer command lets an older wait go, empty. Under the lock.
fn gnss_command(req: &[u8], tok: &[u8; 32]) -> Option<Vec<u8>> {
    // The service not up yet: answered empty now, as the line above says.
    // A `?` here returned None, which holds the call for an answer that nothing would ever give: the GPS driver, started before the modem was up, waited in its first command for good (komodo, 2027-01-01, `diag threads`: gps calling, taken by modem).
    let Some(o) = (unsafe { (*(&raw mut ONLINE)).as_mut() }) else { return Some(Vec::new()) };
    let cmd = &req[1..];
    // The caller's bytes: gnssd's commands are 2 or 14 bytes; anything empty or past one frame is refused, never sent.
    if cmd.is_empty() || cmd.len() > SIT_FRAME_MAX - 12 {
        return Some(Vec::new());
    }
    if let Err(e) = ring_send(&mut o.link, true, CH_GNSS_BOOT, cmd) {
        crate::hw::log(&alloc::format!("gnss_boot: G#{:02X}{:02X} not sent: {e}", cmd.get(1).copied().unwrap_or(0), cmd[0]));
        return Some(Vec::new());
    }
    let due = crate::hw::now() + 2 * crate::hw::freq();
    if let Some((t, _)) = unsafe { (*(&raw mut GNSS_WAIT)).replace((*tok, due)) } {
        ferros_sys::reply(&t, &[]);
    }
    // The service loop woken, so its wait takes the new deadline.
    RUNG.fetch_add(1, core::sync::atomic::Ordering::Release);
    ferros_sys::wake(&RUNG, 1);
    None
}

/// A frame from the CP on channel 240: its payload to the waiting command, else logged (the CP's own word about the core). Under the lock.
fn gnss_answer(rep: &mut Vec<u8>, t_ms: u64, body: &[u8]) {
    match unsafe { (*(&raw mut GNSS_WAIT)).take() } {
        Some((t, _)) => {
            ferros_sys::reply(&t, body);
        }
        None => line(rep, alloc::format!("t={t_ms} ms: gnss_boot from the CP, nobody waiting: {}\n", hexs(&|i| body[i as usize], body.len().min(16) as u32))),
    }
}

/// The waiting command given up once its 2 s are past (answered empty). Under the lock.
fn gnss_expire_locked() {
    if let Some((t, due)) = unsafe { *(&raw const GNSS_WAIT) } {
        if crate::hw::now() > due {
            unsafe { *(&raw mut GNSS_WAIT) = None };
            ferros_sys::reply(&t, &[]);
        }
    }
}

/// When the waiting command is given up, 0 for none.
fn gnss_due() -> u64 {
    unsafe { (*(&raw const GNSS_WAIT)).map_or(0, |w| w.1 + 1) }
}

/// rmnet G#11: `offset u32` then bytes, copied into GNSS_FW from that offset (cpif's `IOCTL_LOAD_GNSS_IMAGE`, done by hand). → [0], [1] without the window's grant, [3] past the window.
fn gnss_write(req: &[u8]) -> Vec<u8> {
    // WHY the checks: the offset and length are the caller's; past GNSS_FW is the CP's IPC memory, and an absent grant is a slot that is no window.
    if req.len() < 5 {
        return alloc::vec![3];
    }
    if ferros_sys::dma(crate::hw::cap(S_GNSS)) != GNSS_FW {
        return alloc::vec![1];
    }
    let off = u32::from_le_bytes([req[1], req[2], req[3], req[4]]) as u64;
    let b = &req[5..];
    if off + b.len() as u64 > GNSS_FW_LEN {
        return alloc::vec![3];
    }
    // Whole 8-byte words where the offset allows (Device memory, one store a word), the rest a byte at a time.
    let mut k = 0usize;
    while k < b.len() && (off + k as u64) % 8 != 0 {
        GnssFw::write8(off + k as u64, b[k]);
        k += 1;
    }
    let words: Vec<u64> = b[k..].chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    GnssFw::write_words(off + k as u64, &words);
    k += words.len() * 8;
    while k < b.len() {
        GnssFw::write8(off + k as u64, b[k]);
        k += 1;
    }
    unsafe { core::arch::asm!("dsb sy") };
    alloc::vec![0]
}
