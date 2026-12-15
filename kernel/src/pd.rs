//! The SoC's power domains that ferros does not use, switched off (POWER.md, 2026-10-25): ABL leaves every block's domain on — the GPU, the 2D engine, the camera's whole ISP chain, the video codecs, AUR, EH and the TPU read on through EL3 — and ferros had never turned one off. Linux turns idle ones off as its runtime PM finds them unused.
//!
//! The off sequence is Linux's (cal-if/zuma/flexpmu_cal_local_zuma.h `<pd>_off`, cal-if/pmucal_local.c `pmucal_local_disable`): the secure world's save (exynos-pd_el3.c `exynos_pd_tz_save`: SMC G#8200_0410, 0 = going down, the domain's `need_smc` address from zuma-pm-domains.dtsi, group 2), the domain's CMU controller option bit 24 cleared (its own clock controller, reachable while the domain is still on), then PMU CONFIGURATION bit 0 cleared. CONFIGURATION is written and read through EL3 (`priv_reg`; word 0 of each domain block is the one EL3 will read), STATUS (+4) read plainly, as display.rs reads the DPU's; the sequence then waits for STATUS off, bounded as Linux bounds it (`wait_off`), and a power-down that does not finish within the bound stops the pass (`Off::Pending`). The EL3 poison rule (a firmware call that never returns after an access to a block that is down or secure) is an SError left waiting on the core, which EL3 bounces back until it panics (platform.rs `take_serror`): before each firmware call here one waiting is taken at EL2 and named.
//!
//! After a jump Linux's sequence ran into a frozen g2d twice (2026-11-10 and 2026-11-15 b883, the kernel's last line "pd: gating g2d after the jump"). Now each step says itself in the flash log after a jump, each CMU access is checked for an error answer, and a domain whose CMU answered with one is left on with its S2MPUs denied all (`left_on`) instead of hanging the next firmware call. A cut thru the PMU alone is no way out: it never completes and wedges the APM (`off`, measured on b885). `diag pd poison <name>` makes the EL3 poison on purpose (a read of a down domain's CMU) and cures it. After a jump AUR and the TPU, blocks with cores of their own, are fenced and never powered down (`OWN_CORES`, b894).
//!
//! Measured with the screen off (odpm and the gauge, 2026-10-25): the rails' outputs 1558 → 1185 mW (the PLL rail 127 → 25, INT 85 → 23, the GPU's 66 → 15, the camera's 35 → 14), the battery 0.98 → 0.64 W; with the screen on 1.58 → 1.38 W.
//!
//! On by default: the service loop gates every domain here once, 16 s in (`gate_at_boot`). `on` brings a simple domain back — CONFIGURATION bit 0 through EL3, a millisecond, the secure world's restore — without Linux's saved CMU registers, so the block starts from its reset defaults, not from ABL's setup — and it is not yet trusted: a TPU on and off by hand preceded a reset during the next power window (the boot's last crumb G#B4, 2026-10-25), while the same windows on a boot gated once at start ran clean three times. So `diag pd on` is by hand only; the one domain brought back in use is the camera's front end, by the `camera` switch (camera_power.rs), once a boot, its restore the pair of the gating's save. The GPU's embedded part needs a PLL and atomic-alias sequence not written yet: once gated, the GPU stays off until that is.

use crate::platform::priv_reg;

const PMU: u64 = 0x1546_0000;

/// (name, the domain's CMU base, its PMU block offset). Its `need_smc` address is the CMU base + G#1_0204 for each of these (zuma-pm-domains.dtsi).
const DOMAINS: [(&str, usize, u64); 14] = [
    ("g2d", 0x1A80_0000, 0x1E80),
    ("gdc", 0x1D40_0000, 0x1F00),
    ("gse", 0x1D80_0000, 0x1F80),
    ("mcsc", 0x1D00_0000, 0x2000),
    ("mfc", 0x1A40_0000, 0x2080),
    ("rgbp", 0x1C40_0000, 0x2100),
    ("tnr", 0x1CC0_0000, 0x2180),
    ("yuvp", 0x1C80_0000, 0x2200),
    ("bw", 0x1A60_0000, 0x2380),
    ("eh", 0x16C0_0000, 0x2400),
    ("ispfe", 0x1C00_0000, 0x2480),
    // AUR and the TPU last: each has cores and firmware of its own (`OWN_CORES`), and a power-down the APM never finishes holds every one asked after it (b894).
    ("aur", 0x20A0_0000, 0x2300),
    ("tpu", 0x1A30_0000, 0x2500),
    // The GPU last, after its embedded part (`embedded_g3d_off`, a child of this domain).
    ("g3d", 0x1EE0_0000, 0x1A80),
];

fn rd(a: usize) -> u32 {
    unsafe { core::ptr::read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { core::ptr::write_volatile(a as *mut u32, v) }
}
fn ms(n: u64) {
    let t0 = crate::platform::cntpct();
    while crate::platform::cntpct().wrapping_sub(t0) < crate::platform::cntfrq() / 1000 * n {
        core::hint::spin_loop();
    }
}

/// A domain's CONFIGURATION word through EL3 (bit 0: on).
fn conf(off: u64) -> u32 {
    priv_reg(PMU + off, false, 0) as u32
}

fn tz_save(addr: usize) -> i64 {
    let r: i64;
    unsafe { core::arch::asm!("smc #0", inout("x0") 0x8200_0410u64 => r, in("x1") 0u64, in("x2") addr as u64, in("x3") 2u64) };
    r
}

/// The GPU's embedded part (`embedded_g3d_off`): its Q-channel held, its PMU domain off and its STATUS waited for, the Q-channel released, the core clock muxes to their inputs, both GPU PLLs stopped and parked.
/// Whether it reads off: a STATUS that never falls ends it there, the Q-channel held and the clocks untouched, as Linux's sequence stops at its failed wait (pmucal_rae.c PMUCAL_WAIT returns and the rest of the sequence is not run).
fn embedded_g3d_off(out: &mut alloc::vec::Vec<u8>) -> bool {
    const CMU: usize = 0x1EE0_0000;
    let before = conf(0x1C80);
    if before & 1 == 0 {
        out.extend_from_slice(b"embedded_g3d: already off\n");
        return true;
    }
    wr(CMU + 0x3044, (rd(CMU + 0x3044) & !7) | 6);
    let w = priv_reg(PMU + 0x1C80, true, before & !1);
    // Linux waits for EMBEDDED_G3D_STATUS off here (flexpmu_cal_local_zuma.h `embedded_g3d_off`, PMUCAL_WAIT); until 2026-11-29 this waited a flat millisecond and never looked.
    let (done, us) = wait_off(0x1C80);
    if !done {
        out.extend_from_slice(alloc::format!("embedded_g3d: configuration G#{before:X} -> write {w:X} -> G#{:X}, status G#{:X} still on after A#{us} us: its Q-channel left held, the clocks untouched\n", conf(0x1C80), status(0x1C80)).as_bytes());
        return false;
    }
    wr(CMU + 0x3044, (rd(CMU + 0x3044) & !7) | 2);
    for m in [0x0630, 0x0640, 0x0650, 0x0660] {
        wr(CMU + m, rd(CMU + m) & !(1 << 4));
    }
    wr(CMU + 0x0100, rd(CMU + 0x0100) & !(1 << 4));
    wr(CMU + 0x0104, 0x1800_0001);
    wr(CMU + 0x0180, rd(CMU + 0x0180) & !(1 << 4));
    wr(CMU + 0x0184, 0x1800_0001);
    out.extend_from_slice(alloc::format!("embedded_g3d: configuration G#{before:X} -> write {w:X} -> G#{:X}, status off after A#{us} us\n", conf(0x1C80)).as_bytes());
    true
}

/// After a jump, a line on the flash log before each step of a domain's switch: the power cycle that ends a jumped session keeps nothing else, and a step that hangs is then the last one named (2026-11-15, b883: the jump's kernel froze after "pd: gating g2d after the jump", with five steps inside that line).
fn step(name: &str, what: &str) {
    if crate::platform::jumped() {
        crate::flashlog::line(&alloc::format!("pd: {name}: {what}"));
    }
}

/// An SError this core had waiting, taken at EL2 before a firmware call (platform.rs `take_serror`: left waiting, EL3 bounces the call back until it panics), and said: into the report, and after a jump at once into the flash log, since it names the access before it as the one answered with an error.
fn serror_before(name: &str, what: &str, out: &mut alloc::vec::Vec<u8>) {
    if crate::platform::take_serror() {
        let t = alloc::format!("{name}: an SError was waiting before {what}, taken at EL2");
        if crate::platform::jumped() {
            crate::flashlog::line(&alloc::format!("pd: {t}"));
        }
        out.extend_from_slice(alloc::format!("{t}\n").as_bytes());
    }
}

/// A domain's PMU STATUS (the block's +4, bit 0), read plainly: the PMU is readable from here, and EL3's read of a STATUS register does not return it (display.rs `dpu_on`).
fn status(pmu_off: u64) -> u32 {
    rd((PMU + pmu_off) as usize + 4)
}

/// Each domain's S2MPUs (zuma-s2mpu.dtsi, each inside its domain), in front of every DMA its block makes. The GPU's is s2mpu.rs's own (`deny_gpu`).
fn s2mpus(name: &str) -> &'static [usize] {
    match name {
        "g2d" => &[0x1A8A_0000],
        "gdc" => &[0x1D4F_0000],
        "gse" => &[0x1D8A_0000],
        "mcsc" => &[0x1D0D_0000],
        "mfc" => &[0x1A4A_0000],
        "rgbp" => &[0x1C4D_0000, 0x1C51_0000],
        "tnr" => &[0x1CCB_0000, 0x1CCF_0000, 0x1CD3_0000],
        "yuvp" => &[0x1C8A_0000],
        "aur" => &[0x20A8_0000],
        "bw" => &[0x1A67_0000],
        "eh" => &[0x16C7_0000],
        "ispfe" => &[0x1C14_0000, 0x1C18_0000, 0x1C1C_0000],
        "tpu" => &[0x1A37_0000],
        _ => &[],
    }
}

/// A domain left on, `why` said: its block's DMA is stopped at its S2MPUs instead of by its power, each denied all (s2mpu.rs `deny_all`, the hv's steps at the jump), each said with whether its own accesses were answered with an error too.
fn left_on(name: &str, why: &str, out: &mut alloc::vec::Vec<u8>) {
    let mut t = alloc::format!("{name}: left on ({why}); its S2MPUs denied all:");
    for &b in s2mpus(name) {
        step(name, &alloc::format!("denying its S2MPU G#{b:X}"));
        let r = crate::s2mpu::deny_all(b);
        t.push_str(&alloc::format!(" G#{b:X} G#{r:X}{}", if crate::platform::take_serror() { " (an error answered)" } else { "" }));
    }
    if crate::platform::jumped() {
        crate::flashlog::line(&alloc::format!("pd: {t}"));
    }
    out.extend_from_slice(alloc::format!("{t}\n").as_bytes());
}

/// After CONFIGURATION is written off, STATUS is waited for, bounded: Linux waits up to 5 ms (pmucal_rae.c `pmucal_rae_wait`, PMUCAL_WAIT); here 1 << 13 us.
/// The wait is not a nicety: each power-down is run by the APM's firmware (flexpmu, one interrupt group per domain), one at a time, and on b894 (a jump from an Android with its camera open) AUR's never finished: the APM's log ends in its AUR handler (ABL: `dump ff 65 PMUAURHD`, `pend_grp 8000`, AUR's group), EH, ISPFE and TPU (asked after it) never reached STATUS off either, the APM stopped answering (the PMIC reads of the USB path failed) and the APC watchdog reset the Pro 3 s later.
const STATUS_WAIT_US: u64 = 1 << 13;

/// The domains whose blocks run cores and firmware of their own, started thru GSA and clocked thru the APM's DVFS: AUR (the GXP DSP, its cores and its MCU, zuma-gxp.dtsi) and the TPU (the edgetpu and its MCU). Linux powers them down only after their drivers have stopped those cores and taken their clocks down thru the APM; after a jump they may be running Android's work (the camera uses the GXP), and the APM's power-down of AUR never finished on b894 (`STATUS_WAIT_US`).
/// After a jump they are fenced, not powered down, until a sequence that stops their cores first exists; on a cold boot (ABL leaves them idle) they are powered down as before, measured on every boot since 2026-10-25.
const OWN_CORES: [&str; 2] = ["aur", "tpu"];
const OWN_CORES_WHY: &str = "after a jump a block with cores of its own (AUR's GXP, the TPU) may be running, and the APM's power-down of AUR never finished on b894: fenced, not powered down";

/// What `off` left: `Pending` is a power-down asked for that never reached STATUS off within the wait, which the APM still holds, so nothing more may be asked of it.
#[derive(PartialEq)]
enum Off {
    Done,
    Pending,
}

/// STATUS waited for until it reads off, at most `STATUS_WAIT_US`; whether it did, and in how many microseconds.
fn wait_off(pmu_off: u64) -> (bool, u64) {
    let f = crate::platform::cntfrq();
    let t0 = crate::platform::cntpct();
    loop {
        let dt = crate::platform::cntpct().wrapping_sub(t0) * 1_000_000 / f;
        if status(pmu_off) & 1 == 0 {
            return (true, dt);
        }
        if dt > STATUS_WAIT_US {
            return (false, dt);
        }
        core::hint::spin_loop();
    }
}

fn cmu_err(what: &str) -> alloc::string::String {
    alloc::format!("an error answered its CMU's controller option {what}: no secure save, no configuration write, since a power-down the CMU does not answer wedges the APM (b885)")
}

/// Linux's off sequence (flexpmu_cal_local_zuma.h `<pd>_save` then `<pd>_off`): the CMU's controller option read (the save reads it first), the secure save, bit 24 of the controller option cleared, CONFIGURATION off through EL3.
/// The CMU's part is not optional: a domain cut thru the PMU alone (CONFIGURATION off with bit 24 still set) never reached STATUS off, and the APM wedged until its watchdog reset the device (`diag pd cut`, 2026-11-15 b885, removed).
/// Each CMU access is checked for an error answer (an SError, taken at EL2): after a jump the block is as Android left it, and the chord freezes Android in the middle of a domain's job (G2D's driver holds its clock and EL3's protection for each job and gives both back only in its completion), a state Linux's own off never meets. A CMU that answered with an error leaves the domain on, fenced at its S2MPUs (`left_on`).
/// After a jump every step says itself in the flash log first, so a step that hangs is the last one named (b883 froze after "pd: gating g2d after the jump", five steps inside that line).
fn off(name: &str, cmu: usize, pmu_off: u64, out: &mut alloc::vec::Vec<u8>) -> Off {
    // The embedded part first, its STATUS waited for: one still on is a power-down the APM holds, and pd_g3d is not asked after it.
    if name == "g3d" && !embedded_g3d_off(out) {
        return Off::Pending;
    }
    serror_before(name, "its configuration read", out);
    let before = conf(pmu_off);
    if before & 1 == 0 {
        out.extend_from_slice(alloc::format!("{name}: already off\n").as_bytes());
        return Off::Done;
    }
    // STATUS as well, as the hv's jump checks the display's domains: CONFIGURATION is only the request, and reads on while a domain is still coming up or going down. A CMU access in a domain that is down is answered with an error (measured, `diag pd poison`).
    step(name, "reading its status");
    let st = status(pmu_off);
    if st & 1 == 0 {
        out.extend_from_slice(alloc::format!("{name}: requested on (G#{before:X}) but its status reads off (G#{st:X}): left alone, no CMU access\n").as_bytes());
        return Off::Done;
    }
    step(name, "reading the CMU's controller option");
    let opt = rd(cmu + 0x800);
    if crate::platform::take_serror() {
        left_on(name, &cmu_err("read"), out);
        return Off::Done;
    }
    step(name, &alloc::format!("controller option G#{opt:X}; the secure save"));
    serror_before(name, "the secure save", out);
    let s = tz_save(cmu + 0x1_0204);
    step(name, "writing the CMU's controller option");
    wr(cmu + 0x800, opt & !(1 << 24));
    if crate::platform::take_serror() {
        left_on(name, &cmu_err("write"), out);
        return Off::Done;
    }
    step(name, "configuration off thru EL3");
    let w = priv_reg(PMU + pmu_off, true, before & !1);
    let (done, us) = wait_off(pmu_off);
    out.extend_from_slice(alloc::format!("{name}: controller option G#{opt:X}, secure save {s}, configuration G#{before:X} -> write {w:X} -> G#{:X}, status G#{:X} after A#{us} us\n", conf(pmu_off), status(pmu_off)).as_bytes());
    if done {
        return Off::Done;
    }
    left_on(name, &alloc::format!("its power-down asked for never reached status off in A#{us} us: the APM still holds it, and no other domain is asked this pass"), out);
    Off::Pending
}


fn tz_restore(addr: usize) -> i64 {
    let r: i64;
    unsafe { core::arch::asm!("smc #0", inout("x0") 0x8200_0410u64 => r, in("x1") 1u64, in("x2") addr as u64, in("x3") 2u64) };
    r
}

/// STATUS waited for until it reads on, at most `STATUS_WAIT_US` (`wait_off`'s pair): whether it did, and in how many microseconds.
fn wait_on(pmu_off: u64) -> (bool, u64) {
    let f = crate::platform::cntfrq();
    let t0 = crate::platform::cntpct();
    loop {
        let dt = crate::platform::cntpct().wrapping_sub(t0) * 1_000_000 / f;
        if status(pmu_off) & 1 == 1 {
            return (true, dt);
        }
        if dt > STATUS_WAIT_US {
            return (false, dt);
        }
        core::hint::spin_loop();
    }
}

/// A line on the flash log before each step of the GPU's power-on and reset (`g3d_on`, `gpu_fresh`), on every boot: they run once a jump or by hand, and a step that stalls the bus is then the last one named (the first power-on by hand, 2026-11-22 b1109, ended in the APC watchdog with nothing said), with the G3D CMU's PLL words and the domains' status as they stood.
fn trail(what: &str) {
    const CMU: usize = 0x1EE0_0000;
    // Each access first said, then made: an SError left waiting by the last step is taken and named here, before any firmware call can bounce on it (the EL3 poison).
    let waiting = crate::platform::take_serror();
    let cmu = if status(0x1A80) & 1 == 1 && CMU_OPEN.load(core::sync::atomic::Ordering::Relaxed) {
        let v = [rd(CMU + 0x100), rd(CMU + 0x104), rd(CMU + 0x10C), rd(CMU + 0x180), rd(CMU + 0x184), rd(CMU + 0x18C)];
        let e = crate::platform::take_serror();
        alloc::format!("PLL_G3D CON0 G#{:X} CON1 G#{:X} CON3 G#{:X}, L2 CON0 G#{:X} CON1 G#{:X} CON3 G#{:X}{}", v[0], v[1], v[2], v[3], v[4], v[5], if e { ", an error answered" } else { "" })
    } else {
        alloc::string::String::from("the CMU not read")
    };
    crate::flashlog::line(&alloc::format!("gpu fresh: {what} (g3d G#{:X} embedded G#{:X}; {cmu}{})", status(0x1A80), status(0x1C80), if waiting { "; an SError was waiting from the step before" } else { "" }));
}

/// Whether the G3D CMU may be read by `trail`: not between the domain's power-on and its secure restore (b1111, 2026-11-22: read there, every word 0 and the error left waiting, and the secure restore's SMC never returned).
static CMU_OPEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// The G3D CMU's words Linux saves before pd_g3d goes down and writes back after it comes up (flexpmu_cal_local_zuma.h `g3d_save`: the two PLLs' lock times, PLL_G3D's CON2, CON4 and CON5, the shortstop, the bus's DRCG and MEMCLK), at the values ABL leaves and a cold ferros runs the GPU with: read on the Pro with g3d on at the 150 MHz floor (b1108, 2026-11-22). (address, value).
const G3D_RESTORE: [(usize, u32); 10] = [
    (0x1EE0_0000, 0x2EE),
    (0x1EE0_0008, 0x2EE),
    (0x1EE0_0080, 0xFF),
    (0x1EE0_0084, 0xFF),
    (0x1EE0_0108, 0x8000_000F),
    (0x1EE0_0110, 0),
    (0x1EE0_0114, 0),
    (0x1EE0_0820, 0x4111),
    (0x1EE2_0104, 0),
    (0x1EE2_0108, 0),
];

/// pd_g3d and its embedded part on, after Linux (pmucal_local.c `pmucal_local_enable`: the `on` sequence, the secure restore, the saved words; then flexpmu_cal_local_zuma.h `embedded_g3d_on`): CONFIGURATION through EL3 and STATUS waited for, the secure restore of need_smc G#1EE1_0204, `G3D_RESTORE`; then both GPU PLLs' words, CON1 to G#3800_0003, CON3, their lock, their muxes to the PLL; then EMBEDDED_G3D_OUT bit 1 set thru the PMU's atomic set alias (+G#C000), 280 us, the embedded part's CONFIGURATION and STATUS; then the four core clock muxes to their PLL side, each waited for (`mux`). The embedded part before the core muxes is ferros's order from b1123 (GPU.md), Linux's is the other way.
/// Each part only when it reads off (with `top_only` pd_g3d alone); whether both read on at the end. A step whose STATUS never comes, or a CMU access answered with an error, ends it there, said in `out`.
pub fn g3d_on(out: &mut alloc::vec::Vec<u8>, top_only: bool) -> bool {
    const CMU: usize = 0x1EE0_0000;
    const G3D: u64 = 0x1A80;
    const EMB: u64 = 0x1C80;
    serror_before("g3d", "its configuration read", out);
    if conf(G3D) & 1 == 0 || status(G3D) & 1 == 0 {
        let before = conf(G3D);
        CMU_OPEN.store(false, core::sync::atomic::Ordering::Relaxed);
        trail("configuration on thru EL3");
        let w = priv_reg(PMU + G3D, true, before | 1);
        let (done, us) = wait_on(G3D);
        out.extend_from_slice(alloc::format!("g3d: configuration G#{before:X} -> write {w:X} -> G#{:X}, status G#{:X} after A#{us} us\n", conf(G3D), status(G3D)).as_bytes());
        if !done {
            out.extend_from_slice(b"g3d: its status never read on: left as it is\n");
            return false;
        }
        trail("the secure restore");
        serror_before("g3d", "the secure restore", out);
        let r = tz_restore(CMU + 0x1_0204);
        CMU_OPEN.store(true, core::sync::atomic::Ordering::Relaxed);
        trail("the CMU's saved words");
        for &(a, v) in G3D_RESTORE.iter() {
            wr(a, v);
            if crate::platform::take_serror() {
                trail(&alloc::format!("an error answered the saved word at G#{a:X}"));
                out.extend_from_slice(alloc::format!("g3d: an error answered its CMU's saved word at G#{a:X}: left there\n").as_bytes());
                return false;
            }
        }
        out.extend_from_slice(alloc::format!("g3d: secure restore {r}, the CMU's A#{} saved words written\n", G3D_RESTORE.len()).as_bytes());
    }
    if !top_only && (conf(EMB) & 1 == 0 || status(EMB) & 1 == 0) {
        let before = conf(EMB);
        // Both PLLs' words as ABL leaves them, before anything is muxed to them: after pd_g3d's power-on they read their reset values (CON1 2, CON3 0, L2's CON2 G#FF, CON6 G#80_0000, CON7 0; b1115-b1118, 2026-11-22), and `G3D_RESTORE` holds only PLL_G3D's CON2, CON4 and CON5 of them (Linux's `g3d_save` holds both PLLs' CON2 and CON4 to CON8 and DIV_CLK_G3D_ADD_CH_CLK too; their ABL values were not read, b1108). With CON3 0 the core clock muxes switched to a stopped PLL and the bus stalled (b1113, the APC watchdog); with CON1 at 2 a PLL given its PMS never locked (b1115); with Linux's CON1 (G#3800_0003) and L2's other words at reset, muxing PLL_G3D_L2 stalled (b1116). So: each PLL's words but CON0 and CON3 (`G3D_PLL_WORDS`), then CON3 (the PMS and enable: G3D M 122 P 5 S 2, L2 M 130 P 5 S 2, both about 150 MHz, the floor; the GPU service's clock switch then asks ACPM for the rate it wants), their lock waited for (bit 29, STABLE), then the muxes.
        trail("the PLLs' words as ABL leaves them (CON1, CON2, CON4-CON7)");
        for &(o, v) in G3D_PLL_WORDS.iter() {
            wr(CMU + o, v);
            wr(CMU + 0x80 + o, v);
        }
        // CON1 as Linux's `embedded_g3d_on` writes it (G#3800_0003), over ABL's: with ABL's G#1000_0001 (b1122) or the reset value 2 (b1115) neither PLL locked; with G#3800_0003 both locked at once (b1116).
        trail("the PLLs' CON1 as Linux writes it");
        wr(CMU + 0x0104, 0x3800_0003);
        wr(CMU + 0x0184, 0x3800_0003);
        trail("the PLLs' PMS and enable (CON3)");
        wr(CMU + 0x010C, G3D_PLL_CON3);
        wr(CMU + 0x018C, G3D_L2_PLL_CON3);
        let (f, t0) = (crate::platform::cntfrq(), crate::platform::cntpct());
        let mut us = 0;
        while rd(CMU + 0x010C) & rd(CMU + 0x018C) & 1 << 29 == 0 && us <= PLL_LOCK_US {
            us = crate::platform::cntpct().wrapping_sub(t0) * 1_000_000 / f;
            core::hint::spin_loop();
        }
        if rd(CMU + 0x010C) & rd(CMU + 0x018C) & 1 << 29 == 0 {
            trail(&alloc::format!("the PLLs never locked in A#{us} us"));
            out.extend_from_slice(b"embedded_g3d: the GPU's PLLs never locked: left off\n");
            return false;
        }
        trail(&alloc::format!("the PLLs locked after A#{us} us"));
        // The PLLs' own muxes, each alone, its busy bit waited for (`mux`): both switched and read not busy on b1123.
        for (o, what) in [(0x0100, "PLL_G3D's mux"), (0x0180, "PLL_G3D_L2's mux")] {
            if !mux(CMU + o, what, out) {
                return false;
            }
        }
        if crate::platform::take_serror() {
            trail("an error answered the PLLs or their muxes: stopped here");
            out.extend_from_slice(b"embedded_g3d: an error answered its PLLs or their muxes: left off\n");
            return false;
        }
        // The embedded part before the core clock muxes (2026-11-29, from b1123): there the PLLs locked and their muxes switched, and the first core clock mux (COREGROUP_USER) then stayed busy for the whole bound with the embedded part still off, which is that mux's consumer (cmucal-node.c: COREGROUP_USER clocks the GPU's coregroup, its SSMTs, PPMUs, bus bridges and SysMMU's APB), and no CMU access was made after it.
        // Linux's order is the other way (flexpmu_cal_local_zuma.h `embedded_g3d_on`: the four core muxes, then EMBEDDED_G3D_OUT, 280 us, the CONFIGURATION, STATUS) with no wait on any busy bit: its mux writes land while the muxes are still busy and the domain's power-on completes them. Here a CMU access after a busy mux stalled the bus once (b1116), so each mux is waited for, and to have a mux that can settle the domain comes first. Unproven on the device: the next try says whether the embedded part comes up on the oscillator's clock and whether the core muxes then settle.
        trail("EMBEDDED_G3D_OUT bit 1 thru the PMU's atomic set alias, then Linux's 280 us");
        let o = priv_reg(PMU + (0x1CA0 | 0xC000), true, 2);
        let t0 = crate::platform::cntpct();
        while crate::platform::cntpct().wrapping_sub(t0) < crate::platform::cntfrq() * 0x118 / 1_000_000 {
            core::hint::spin_loop();
        }
        trail(&alloc::format!("EMBEDDED_G3D_OUT set ({o:X}); the embedded configuration on thru EL3"));
        let w = priv_reg(PMU + EMB, true, before | 1);
        let (done, us) = wait_on(EMB);
        trail(&alloc::format!("the embedded part's status {} after A#{us} us", if done { "on" } else { "NOT on" }));
        out.extend_from_slice(alloc::format!("embedded_g3d: out set {o:X}, configuration G#{before:X} -> write {w:X} -> G#{:X}, status G#{:X} after A#{us} us\n", conf(EMB), status(EMB)).as_bytes());
        if !done {
            trail("the embedded part's status never read on: stopped here, the core muxes not switched");
            out.extend_from_slice(b"embedded_g3d: its status never read on: left as it is, the core clock muxes not switched\n");
            return false;
        }
        // What the core muxes switch to, read before they switch (each for the record: their values at ABL and after a power-on were never read): the dividers behind COREGROUP_USER (DIV_CLK_G3D_L2_GLB, G#1804) and STACKS_USER (DIV_CLK_G3D_STACKS, G#1810), DIV_CLK_G3D_ADD_CH_CLK (G#1800) and both PLLs' CON8 (G#120, G#1A0), which Linux's `g3d_save` holds and ferros does not write, and each core mux's CON1 (its automatic clock gating, bit 28).
        trail(&alloc::format!(
            "before the core muxes: DIV G#1800 G#{:X} G#1804 G#{:X} G#1810 G#{:X}; CON8 G#{:X} L2 G#{:X}; mux CON1 G#{:X} G#{:X} G#{:X} G#{:X}",
            rd(CMU + 0x1800), rd(CMU + 0x1804), rd(CMU + 0x1810), rd(CMU + 0x0120), rd(CMU + 0x01A0), rd(CMU + 0x0634), rd(CMU + 0x0644), rd(CMU + 0x0654), rd(CMU + 0x0664)
        ));
        for (o, what) in [(0x0630, "COREGROUP_USER"), (0x0640, "STACKS_USER"), (0x0650, "TOP_USER"), (0x0660, "TRACE_USER")] {
            if !mux(CMU + o, what, out) {
                return false;
            }
        }
        if crate::platform::take_serror() {
            trail("an error answered the core clock muxes: stopped here");
            out.extend_from_slice(b"embedded_g3d: an error answered its core clock muxes: left as it is\n");
            return false;
        }
        // The words of Linux's `g3d_save` that read otherwise after this power-on than on a GPU the bootloader powered (`diag pd words g3d`, the Pro, b152 cold against b153 after `pd cycle gpu`, 2026-12-15; every other of the 85 read the same): the bus clock's divider (DIV_CLK_G3D_NOCP, 2 against 0: the bus at three times its clock), MUX_CLK_G3D_TOP's source (2 against 0), both controller options' top bits, and the clock divider step's two words.
        // The divider and the mux each with its busy bit (16) waited for before the next CMU access, as the muxes above; the four others hold no busy bit (bit 16 is theirs).
        for (o, v, what) in [(0x1808, 2, "DIV_CLK_G3D_NOCP"), (0x1008, 2, "MUX_CLK_G3D_TOP")] {
            trail(&alloc::format!("{what} (G#{:X}, G#{:X}) to G#{v:X}", CMU + o, rd(CMU + o)));
            wr(CMU + o, v);
            let (f, t0) = (crate::platform::cntfrq(), crate::platform::cntpct());
            let mut us = 0;
            while rd(CMU + o) & 1 << 16 != 0 && us <= PLL_LOCK_US {
                us = crate::platform::cntpct().wrapping_sub(t0) * 1_000_000 / f;
                core::hint::spin_loop();
            }
            if rd(CMU + o) & 1 << 16 != 0 {
                trail(&alloc::format!("{what} still busy after A#{us} us: stopped here"));
                out.extend_from_slice(alloc::format!("embedded_g3d: {what} stayed busy: left as it is\n").as_bytes());
                return false;
            }
        }
        trail("the controller options and the clock divider step as the bootloader leaves them");
        for (o, v) in [(0x0800, 0xF11F_F03Fu32), (0x0804, 0xF11F_F03F), (0x0844, 0xFFF0_41C1), (0x0830, 1)] {
            wr(CMU + o, v);
        }
        if crate::platform::take_serror() {
            trail("an error answered the bootloader's words: stopped here");
            out.extend_from_slice(b"embedded_g3d: an error answered the bootloader's words: left as it is\n");
            return false;
        }
        trail("embedded_g3d on, its four core clock muxes on their PLLs");
    }
    true
}

/// One G3D clock mux switched to its PLL side (CON0 bit 4) and its busy bit (16) waited for, at most `PLL_LOCK_US`, before any other access to the CMU: on b1116 PLL_G3D's mux read G#1_0010 (busy) after its switch and the next CMU write stalled the bus. A mux that stays busy ends the power-on there (no further CMU access, the GPU left with no service) instead of the watchdog. On the trail before and after, with the word.
fn mux(a: usize, what: &str, out: &mut alloc::vec::Vec<u8>) -> bool {
    let w0 = rd(a);
    trail(&alloc::format!("{what} (G#{a:X}, G#{w0:X}) to its PLL side"));
    wr(a, w0 | 1 << 4);
    let (f, t0) = (crate::platform::cntfrq(), crate::platform::cntpct());
    let mut us = 0;
    while rd(a) & 1 << 16 != 0 && us <= PLL_LOCK_US {
        us = crate::platform::cntpct().wrapping_sub(t0) * 1_000_000 / f;
        core::hint::spin_loop();
    }
    let w1 = rd(a);
    if w1 & 1 << 16 != 0 {
        trail(&alloc::format!("{what} still busy after A#{us} us (G#{w1:X}): stopped here"));
        out.extend_from_slice(alloc::format!("embedded_g3d: {what} (G#{a:X}) stayed busy (G#{w1:X}): left as it is\n").as_bytes());
        return false;
    }
    trail(&alloc::format!("{what} switched, not busy after A#{us} us (G#{w1:X})"));
    true
}

/// The GPU PLLs' CON3 at the floor ABL leaves them (read on the Pro, b1108 and b1111, 2026-11-22: G#807A_0502 and G#A082_0502 with the lock bit, 29, set): enable (bit 31), M (bits 16-25), P (bits 8-13), S (bits 0-2).
const G3D_PLL_CON3: u32 = 0x807A_0502;
const G3D_L2_PLL_CON3: u32 = 0x8082_0502;
/// Each GPU PLL's words but CON0 (its mux) and CON3 (its PMS and enable), at PLL_G3D's offsets (PLL_G3D_L2's are G#80 on), as ABL leaves them, the same for both PLLs (read on the Pro, b1108, 2026-11-22): CON1 G#1000_0001, CON2 G#8000_000F, CON4 0, CON5 0, CON6 G#A0C0_0000, CON7 G#F000.
const G3D_PLL_WORDS: [(usize, u32); 6] = [(0x104, 0x1000_0001), (0x108, 0x8000_000F), (0x110, 0), (0x114, 0), (0x118, 0xA0C0_0000), (0x11C, 0xF000)];
/// The PLLs' lock bound: their lock time is G#2EE cycles of the 24.576 MHz oscillator, about 30 us.
const PLL_LOCK_US: u64 = 1 << 10;

/// The GPU's registers (GPU.md): GPU_IRQ_RAWSTAT, GPU_IRQ_CLEAR, GPU_COMMAND, MCU_CONTROL, MCU_STATUS, GPU_STATUS.
const GPU: usize = 0x1F00_0000;

/// The GPU taken from whatever state it is in to its reset, the cold boot's starting point, with nothing of what ran on it adopted (the jump is a killswitch: feedback, "never adopt what Android started"; owner, 2026-11-21: "if we can bring up GPU and all hardware after a jump, that would be excellent"): powered on if a domain is down (`g3d_on`), its S2MPU denied all (the domain's power-on leaves it in an unknown state, and until the reset the MCU and every address space may still hold the last system's page tables), then a hard reset (GPU_COMMAND G#201, kbase's GPU_COMMAND_HARD_RESET: the MCU, the shader cores, the L2 and every address space back to reset; RESET_COMPLETED waited for, bounded). The GPU service then loads the MCU's firmware afresh as on a cold boot.
/// What it found and did goes into `out`, a line a step. Whether the GPU is at reset and powered: then the caller fences it to gpu-mem (s2mpu.rs `fence_gpu`) and the GPU service may start; else it stays denied and no service starts.
/// `power`: what is done with the domains (`Power`). The boot passes `On` since 2026-12-15 (b156 and b157 on the Pro: the power-on whole, the service up, gputest matching the CPU on all 4096 pixels); `Leave` was the boot's until then.
pub fn gpu_fresh(out: &mut alloc::vec::Vec<u8>, power: Power) -> bool {
    let found = alloc::format!("found: g3d configuration G#{:X} status G#{:X}, embedded G#{:X} status G#{:X}", conf(0x1A80), status(0x1A80), conf(0x1C80), status(0x1C80));
    out.extend_from_slice(found.as_bytes());
    let mut on_already = status(0x1A80) & 1 == 1 && status(0x1C80) & 1 == 1;
    if on_already {
        out.extend_from_slice(alloc::format!("; MCU_CONTROL G#{:X} MCU_STATUS G#{:X} GPU_STATUS G#{:X} AS0 TRANSTAB G#{:X}_{:08X} SHADER_READY G#{:X} L2_READY G#{:X}\n", rd(GPU + 0x700), rd(GPU + 0x704), rd(GPU + 0x34), rd(GPU + 0x2404), rd(GPU + 0x2400), rd(GPU + 0x140), rd(GPU + 0x160)).as_bytes());
    } else {
        out.push(b'\n');
    }
    // The crowbar's own power-down, as the modem's and WiFi's bring-ups begin with theirs (owner, 2026-11-29): whatever is on goes down by Linux's off, so the power-on below starts from a domain at its reset as a block Android powered down would be.
    // A GPU with both domains on is reset first, its S2MPU denied all: the hard reset stops its MCU and its cores, so the APM's power-down meets an idle block (b894: the APM's power-down of AUR, a block with cores still running, never finished and wedged the APM).
    if power == Power::Cycle && status(0x1A80) & 1 == 1 {
        if on_already {
            trail("the crowbar's power-down: denying the GPU's S2MPU");
            let d = crate::s2mpu::deny_all(crate::s2mpu::GPU_S2MPU);
            trail(&alloc::format!("the crowbar's power-down: denied G#{d:X}; the hard reset first, so the APM powers down an idle GPU"));
            if !hard_reset(out) {
                trail("the crowbar's power-down: the hard reset did not complete; stopped here, the GPU left on and denied");
                out.extend_from_slice(b"the hard reset before the power-down did not complete: left on and denied, no power-down asked of the APM\n");
                return false;
            }
        }
        trail("the crowbar's power-down: Linux's off, embedded_g3d first, then pd_g3d");
        if off("g3d", 0x1EE0_0000, 0x1A80, out) == Off::Pending || status(0x1A80) & 1 == 1 {
            trail("the crowbar's power-down did not finish: stopped here, the GPU left denied");
            out.extend_from_slice(b"the power-down did not finish: left as it is, denied, no power-on\n");
            return false;
        }
        trail("the crowbar's power-down: both domains off");
        on_already = false;
    }
    if !on_already {
        if power == Power::Leave {
            out.extend_from_slice(b"a domain down: left down and denied, no GPU service (its power-on is not yet proven on the device)\n");
            return false;
        }
        if !g3d_on(out, false) {
            return false;
        }
        trail("powered on; reading the GPU's MCU_STATUS");
        out.extend_from_slice(alloc::format!("powered on: MCU_STATUS G#{:X}\n", rd(GPU + 0x704)).as_bytes());
    }
    trail("denying the GPU's S2MPU");
    let d = crate::s2mpu::deny_all(crate::s2mpu::GPU_S2MPU);
    trail("the GPU's hard reset");
    out.extend_from_slice(alloc::format!("S2MPU denied all G#{d:X}; ").as_bytes());
    hard_reset(out)
}

/// What `gpu_fresh` does with the GPU's domains.
#[derive(PartialEq, Clone, Copy)]
pub enum Power {
    /// A domain found down stays down (the boot's until 2026-12-15).
    Leave,
    /// A domain found down is powered on (`g3d_on`); one found on is kept (`diag pd on g3d`).
    On,
    /// The crowbar: anything on is reset and powered down first, then powered on afresh (`diag pd fresh gpu`).
    Cycle,
}

/// The GPU's hard reset (GPU_COMMAND G#201, kbase's GPU_COMMAND_HARD_RESET: the MCU, the shader cores, the L2 and every address space back to reset), RESET_COMPLETED waited for, bounded at `RESET_WAIT_US`; a line into `out`. Whether it completed with no error answered. Both domains must be on (the GPU's registers lie in the embedded part).
fn hard_reset(out: &mut alloc::vec::Vec<u8>) -> bool {
    wr(GPU + 0x24, 1 << 8);
    wr(GPU + 0x30, 0x201);
    let f = crate::platform::cntfrq();
    let t0 = crate::platform::cntpct();
    let (mut done, mut us) = (false, 0);
    while us <= RESET_WAIT_US {
        us = crate::platform::cntpct().wrapping_sub(t0) * 1_000_000 / f;
        if rd(GPU + 0x20) & 1 << 8 != 0 {
            done = true;
            break;
        }
        core::hint::spin_loop();
    }
    wr(GPU + 0x24, 1 << 8);
    let err = crate::platform::take_serror();
    out.extend_from_slice(alloc::format!("hard reset {} after A#{us} us{}: MCU_STATUS G#{:X} GPU_STATUS G#{:X} AS0 TRANSTAB G#{:X} SHADER_READY G#{:X} L2_READY G#{:X}\n", if done { "completed" } else { "NOT completed" }, if err { " (an error answered)" } else { "" }, rd(GPU + 0x704), rd(GPU + 0x34), rd(GPU + 0x2400), rd(GPU + 0x140), rd(GPU + 0x160)).as_bytes());
    done && !err
}

/// The hard reset's bound: kbase waits up to 500 ms (`RESET_TIMEOUT`); a soft reset measured 10 us on a cold boot (GPU.md "Online").
const RESET_WAIT_US: u64 = 1 << 16;

/// A simple domain back on (the GPU: `g3d_on`): CONFIGURATION bit 0 through EL3, a millisecond, the secure world's restore.
pub fn on(name: &str, out: &mut alloc::vec::Vec<u8>) {
    // `g3d-top`: pd_g3d alone, its embedded part left off (a measure: what the PLLs read then, and what ACPM's DVFS makes of them).
    if name == "g3d" || name == "g3d-top" {
        g3d_on(out, name == "g3d-top");
        return;
    }
    let Some(&(_, cmu, pmu_off)) = DOMAINS.iter().find(|d| d.0 == name && d.0 != "g3d") else {
        out.extend_from_slice(alloc::format!("{name}: no on sequence here\n").as_bytes());
        return;
    };
    let before = conf(pmu_off);
    if before & 1 == 1 {
        return;
    }
    let w = priv_reg(PMU + pmu_off, true, before | 1);
    ms(1);
    let r = tz_restore(cmu + 0x1_0204);
    // The front end's restore is the camera's prepare call (the same SMC): made a second time it never returns (2026-10-21), so the camera's `PREPARED` must know it was made (camera.rs `prepare_once`).
    if name == "ispfe" {
        crate::camera::mark_prepared();
    }
    out.extend_from_slice(alloc::format!("{name}: configuration G#{before:X} -> write {w:X} -> G#{:X}, secure restore {r}\n", conf(pmu_off)).as_bytes());
}

/// Whether a domain's CONFIGURATION reads on (through EL3).
pub fn is_on(name: &str) -> bool {
    DOMAINS.iter().find(|d| d.0 == name).map(|&(_, _, off)| conf(off) & 1 == 1).unwrap_or(true)
}

static mut GATED: bool = false;
/// From the service loop, once, `after` the service started: every domain here off, the result into the flash log.
pub fn gate_at_boot(booted_for: u64, after: u64) {
    if unsafe { GATED } || booted_for < after {
        return;
    }
    unsafe { GATED = true };
    let mut out = alloc::vec::Vec::new();
    // An SError waiting from anything before this pass would hang its first firmware call (the configuration read below): taken first, and named.
    serror_before("pass", "the first domain", &mut out);
    let mut pending: Option<&str> = None;
    // The GPU stays as ABL leaves it, powered and clocked, since ferros drives it (GPU.md, 2026-11-04): this file has its off sequence but no on, which needs its PLLs back through ACPM's DVFS. Gating it saved about 50 mW (its rail 66 to 15 mW, 2026-10-25); the GPU driver will gate it itself once it has a power switch with both directions.
    // The front end's too while the camera switch brought it on before this pass (a camera opened in a boot's first 16 s): the driver is streaming thru it.
    for (i, &(name, cmu, pmu_off)) in DOMAINS.iter().enumerate().filter(|(_, d)| d.0 != "g3d" && !(d.0 == "ispfe" && crate::camera_power::fe_on())) {
        // Said before each domain is gated, crumb and line both (the crumb G#E0 + its index, the core's note), so a hang inside one names it: twice a jump froze the kernel's core in this pass with nothing logged after the display's fence (2026-11-09).
        crate::platform::crumb(0xE0 + i as u64);
        let jumped = crate::platform::jumped();
        if jumped {
            crate::flashlog::line(&alloc::format!("pd: gating {name} after the jump"));
        }
        // Not asked of the APM: everything after a power-down it still holds (it runs them one at a time, b894), and after a jump the blocks with cores of their own.
        let why = match (pending, jumped && OWN_CORES.contains(&name)) {
            (Some(p), _) => Some(alloc::format!("{p}'s power-down still held by the APM: nothing more asked of it")),
            (None, true) => Some(alloc::string::String::from(OWN_CORES_WHY)),
            (None, false) => None,
        };
        match why {
            Some(why) => {
                serror_before(name, "its configuration read", &mut out);
                if conf(pmu_off) & 1 == 0 && status(pmu_off) & 1 == 0 {
                    out.extend_from_slice(alloc::format!("{name}: already off\n").as_bytes());
                } else {
                    left_on(name, &why, &mut out);
                }
            }
            None => {
                if off(name, cmu, pmu_off, &mut out) == Off::Pending {
                    pending = Some(name);
                }
            }
        }
    }
    for l in out.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
        if let Ok(t) = core::str::from_utf8(l) {
            crate::flashlog::line(&alloc::format!("pd: {t}"));
        }
    }
}

/// What the service loop does after a `diag pd` (it holds the vault the capsules come from).
#[derive(PartialEq)]
pub enum Follow {
    Nothing,
    /// The GPU came to its reset and was fenced to gpu-mem: the GPU service is started from its capsule, as the boot starts it.
    GpuService,
}

/// The GPU brought to its reset by `gpu_fresh` and fenced to gpu-mem, refused while a GPU service runs; `Follow::GpuService` when fenced, for the service start.
fn gpu_by_hand(power: Power, out: &mut alloc::vec::Vec<u8>) -> Follow {
    if crate::process::running(b"gpu") {
        out.extend_from_slice(b"gpu: the GPU service is running: refused (diag kill gpu first)\n");
        return Follow::Nothing;
    }
    if !gpu_fresh(out, power) {
        trail("not at its reset: no fence to gpu-mem, no service");
        return Follow::Nothing;
    }
    trail("at its reset; fencing the GPU's S2MPU to gpu-mem");
    let r = crate::s2mpu::fence_gpu();
    trail(&alloc::format!("fenced to gpu-mem G#{r:X} (1 = fenced){}", if r == 1 { "; the GPU service next" } else { "; no service" }));
    out.extend_from_slice(alloc::format!("gpu: fenced to gpu-mem G#{r:X} (1 = fenced)\n").as_bytes());
    if r == 1 { Follow::GpuService } else { Follow::Nothing }
}

/// Every word of the G3D CMU that Linux's `g3d_save` holds (flexpmu_cal_local_zuma.h), as offsets from G#1EE0_0000, in its order: the lock times, both PLLs' words, the dividers, the muxes, the user muxes, the Q-channel words (G#3000, G#3004, G#3034 to G#30B8), the controller options and the clock divider steps; then the bus's DRCG and MEMCLK (G#1EE2_0104, G#1EE2_0108).
/// ferros's own power-on writes ten of them and the PLLs' (`G3D_RESTORE`, `G3D_PLL_WORDS`): `diag pd words g3d` reads them all, so a GPU the bootloader powered and one ferros powered can be told apart word by word (2026-12-15: the first whole power-on, b151, ended in a watchdog reset once the service used the GPU).
const G3D_SAVED: [usize; 38] = [
    0x0000, 0x0008, 0x0080, 0x0084, 0x0108, 0x0110, 0x0114, 0x011C, 0x0120, 0x0188, 0x0190, 0x0194, 0x019C, 0x01A0, 0x0118, 0x0198, 0x1800, 0x1804, 0x1808, 0x180C, 0x1810, 0x1814, 0x1000, 0x1004, 0x1008, 0x0600, 0x0610, 0x0620, 0x0630, 0x0640, 0x0650, 0x0660, 0x010C, 0x018C, 0x0100, 0x0104, 0x0180, 0x0184,
];
const G3D_SAVED_TAIL: [usize; 11] = [0x0800, 0x0804, 0x0840, 0x0844, 0x0834, 0x0838, 0x083C, 0x0830, 0x0820, 0x2_0104, 0x2_0108];

/// `diag pd words g3d`: each of `g3d_save`'s words as it reads now, offset then value, refused with pd_g3d down or between its power-on and its secure restore (a CMU read there is answered with an error: b1111).
fn g3d_words(out: &mut alloc::vec::Vec<u8>) {
    const CMU: usize = 0x1EE0_0000;
    if status(0x1A80) & 1 == 0 || !CMU_OPEN.load(core::sync::atomic::Ordering::Relaxed) {
        out.extend_from_slice(b"g3d: down, or its CMU not yet restored: not read\n");
        return;
    }
    // The Q-channel words: G#3000, G#3004, then G#3034 to G#30B8, a word each.
    let q = [0x3000usize, 0x3004].into_iter().chain((0x3034..=0x30B8).step_by(4));
    for o in G3D_SAVED.iter().copied().chain(q).chain(G3D_SAVED_TAIL.iter().copied()) {
        let v = rd(CMU + o);
        let e = crate::platform::take_serror();
        out.extend_from_slice(alloc::format!("G#{o:X} G#{v:X}{}\n", if e { " (an error answered)" } else { "" }).as_bytes());
    }
}

/// `diag pd`: every domain's CONFIGURATION through EL3. `diag pd off|on <name>|all`: the off sequence, or a simple domain back on. `diag pd poison <name>`: the EL3 poison made and cured, on a domain that is down.
/// `diag pd on g3d`: the GPU's power-on (`g3d_on`) when a domain is down, then its reset, the fence and the GPU service (`gpu_fresh` with `Power::On`). `diag pd fresh gpu`: the GPU's crowbar, its own power-down first (`Power::Cycle`), then the same. `diag pd fresh aoc [open]`: the AoC's crowbar (aoc.rs `aoc_fresh`), its cold start then run by the service loop.
pub fn diag(args: &str, out: &mut alloc::vec::Vec<u8>) -> Follow {
    let mut w = args.split_whitespace();
    match (w.next(), w.next()) {
        (Some("on"), Some("g3d-top")) => on("g3d-top", out),
        (Some("on"), Some("g3d")) => return gpu_by_hand(Power::On, out),
        // `diag pd fresh aoc`: refused while a process speaks to the AoC (the sensors process, the audio service): each would go on talking to a firmware being taken down. `open` leaves the AoC's S2MPU open for the start, as a cold boot has it, instead of refitting the fence to the firmware's own map.
        (Some("fresh"), Some("aoc")) => {
            for p in [&b"sensors"[..], b"audio"] {
                if crate::process::running(p) {
                    out.extend_from_slice(alloc::format!("aoc: the {} process is running: refused (diag kill {} first)\n", core::str::from_utf8(p).unwrap_or("?"), core::str::from_utf8(p).unwrap_or("?")).as_bytes());
                    return Follow::Nothing;
                }
            }
            crate::aoc::aoc_fresh(out, w.next() == Some("open"));
        }
        (Some("on"), Some(which)) => {
            for &(name, _, _) in DOMAINS.iter().filter(|d| which == "all" || d.0 == which) {
                on(name, out);
            }
        }
        (Some("off"), Some(which)) => {
            // A power-down the APM still holds ends the walk: it runs them one at a time.
            for &(name, cmu, pmu_off) in DOMAINS.iter().filter(|d| which == "all" || d.0 == which) {
                if off(name, cmu, pmu_off, out) == Off::Pending {
                    break;
                }
            }
        }
        // `diag pd fresh gpu`: the GPU's crowbar by hand (`gpu_fresh` with its own power-down first, then the fence to gpu-mem and the GPU service), refused while a GPU service runs.
        (Some("fresh"), Some("gpu")) => return gpu_by_hand(Power::Cycle, out),
        (Some("words"), Some("g3d")) => g3d_words(out),
        // `diag pd words nocl1a`: every word of Linux's `nocl1a_save` (flexpmu_cal_local_zuma.h, 134 of them) as it reads now, offset from G#2640_0000 then value: three dividers, the user mux, the Q-channel words (G#3000, G#3084 to G#3178), their second bank (G#7000, G#7084 to G#7178), the controller option, the divider step, and the bus's DRCG and MEMCLK.
        // Read to tell a jumped session from a cold one word by word (2026-12-15: `diag pd nocl1a`'s five words read the same on both). Refused with the domain down, where a CMU read is answered with an error.
        (Some("words"), Some("nocl1a")) => {
            const CMU: usize = 0x2640_0000;
            if status(0x2880) & 1 == 0 {
                out.extend_from_slice(b"nocl1a: down: not read\n");
                return Follow::Nothing;
            }
            let head = [0x1800usize, 0x1804, 0x1808, 0x0600, 0x3000];
            let q = (0x3084usize..=0x3178).step_by(4).chain(core::iter::once(0x7000)).chain((0x7084..=0x7178).step_by(4));
            for o in head.into_iter().chain(q).chain([0x0800, 0x0840, 0x2_0104, 0x2_0108]) {
                let v = rd(CMU + o);
                let e = crate::platform::take_serror();
                out.extend_from_slice(alloc::format!("G#{o:X} G#{v:X}{}\n", if e { " (an error answered)" } else { "" }).as_bytes());
            }
        }
        // `diag pd nocl1a`: the domain the GPU's four bus links end in (BLK_NOCL1A, its CMU at G#2640_0000, its PMU words at G#2880; Linux powers it on and off, flexpmu_cal_local_zuma.h `nocl1a_on`), read only: its CONFIGURATION and STATUS, and with it on its controller option and the four links' Q-channel words (LH_ACEL_MI_D0 to D3_G3D).
        // Read to tell a jumped session from a cold one (2026-12-15, b163: the GPU powered on after a jump and its first memory access was answered with a bus error, nothing latched in its S2MPU).
        (Some("nocl1a"), None) => {
            const CMU: usize = 0x2640_0000;
            let (c, st) = (conf(0x2880), status(0x2880));
            out.extend_from_slice(alloc::format!("nocl1a: configuration G#{c:X} status G#{st:X}").as_bytes());
            if st & 1 == 1 {
                let v = [rd(CMU + 0x800), rd(CMU + 0x3090), rd(CMU + 0x309C), rd(CMU + 0x30A4), rd(CMU + 0x30A8)];
                let e = crate::platform::take_serror();
                out.extend_from_slice(alloc::format!("; controller option G#{:X}; the GPU's links D0 G#{:X} D1 G#{:X} D2 G#{:X} D3 G#{:X}{}", v[0], v[1], v[2], v[3], v[4], if e { " (an error answered)" } else { "" }).as_bytes());
            } else {
                out.extend_from_slice(b"; down: its CMU not read");
            }
            out.push(b'\n');
        }
        // `diag pd cycle gpu`: the crowbar as `fresh gpu`, but no GPU service after it: the GPU is left powered, at its reset and fenced, so its CMU can be read (`words g3d`) before anything uses it.
        (Some("cycle"), Some("gpu")) => {
            let _ = gpu_by_hand(Power::Cycle, out);
        }
        (Some("poison"), Some(which)) => {
            // The EL3 poison and its cure, on purpose: one read of a domain's CMU (its controller option, a word Linux reads before every off) with the domain down, which is answered with an error; whether an SError then waits on this core; taken at EL2; then a firmware call. Refused unless the domain reads down, so it is never a live block's register.
            for &(name, cmu, pmu_off) in DOMAINS.iter().filter(|d| d.0 == which) {
                if conf(pmu_off) & 1 == 1 || status(pmu_off) & 1 == 1 {
                    out.extend_from_slice(alloc::format!("{name}: on, refused (the test needs it down)\n").as_bytes());
                    continue;
                }
                let v = rd(cmu + 0x800);
                let isr: u64;
                unsafe { core::arch::asm!("dsb sy", "isb", "mrs {i}, isr_el1", i = out(reg) isr) };
                let taken = crate::platform::take_serror();
                out.extend_from_slice(alloc::format!("{name}: CMU G#{:X} read G#{v:X} with the domain down; ISR_EL1 G#{isr:X}, an SError taken at EL2 {taken}; then EL3 reads its configuration G#{:X}\n", cmu + 0x800, conf(pmu_off)).as_bytes());
            }
        }
        _ => {
            for &(name, _, pmu_off) in DOMAINS.iter() {
                out.extend_from_slice(alloc::format!("{name} G#{:X} ", conf(pmu_off)).as_bytes());
            }
            out.extend_from_slice(alloc::format!("embedded_g3d G#{:X}\n", conf(0x1C80)).as_bytes());
        }
    }
    Follow::Nothing
}
