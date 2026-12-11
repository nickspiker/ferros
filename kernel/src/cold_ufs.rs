//! The cold boot's UFS: the device powered back on and the link brought up for the vault.
//!
//! Where the seed started this kernel the link is the seed's, up and in the fast mode, and is adopted (`adopt_seed`, `bring_up`; docs/ONE-VAULT.md "The kernel adopts the seed's UFS link, as built"); the rest of this is the path with no seed.
//! On a cold boot ABL leaves the UFS device POWERED OFF (see `power_on_device`), which is why every register-identical bring-up attempt met a silent device (UFS.md). With VCC restored, full_init's link startup succeeds. The on-demand link-startup probe (`bridge diag ufs`: the pristine register file, PMA/PA snapshots, the full_init report and MMIO trace) left on 2026-11-01 with the wall long solved (KERNEL-OUT.md order 10); git history keeps it.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

const UFS_BASE: usize = 0x1320_0000;
/// HSI2 S2MPU in front of the UFS DMA master.
const S2MPU_HSI2: usize = 0x131F_0000;

fn rd(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}

/// GPIO_PERIC0 bank gpp0 (zuma.dtsi pinctrl@10840000): CON at +0 (4 bits per pin), DAT at +4. gpp0-1 switches the UFS device's VCC rail (zuma-ufs.dtsi ufs_fixed_vcc, enable-active-high).
const GPP0: usize = 0x1084_0000;

/// The HSI2 system register block (sysreg_hsi2; docs/WIFI.md's register map from zuma-pcie.dtsi, process.rs's `hsi2-sysreg` grant, and the `sysreg_ufs@13020000` of docs/UFS.md whose +G#710 `bring_up` reads and writes at every cold boot). Not the clock block CMU_HSI2 at G#1300_0000.
const SYSREG_HSI2: usize = 0x1302_0000;
/// HSI2_KDN_CONTROL_MONITOR (Google's ufs-pixel-crypto.c, an offset from the HSI2 system register block, read by Linux thru that block's regmap): bit 0 MKE_MONITOR (master keys enabled: wrapped keys thru the KDN), bit 1 DT_MONITOR, bit 2 RDY_MONITOR.
const KDN_CONTROL_MONITOR: usize = SYSREG_HSI2 + 0x400;

/// The UFS inline crypto block (Samsung FMP) as this boot finds it, as one kept line: two reads, nothing written, no SMC (owner, 2026-12-10: RAW clips are to be sealed by the controller's AES-256-XTS, and what ferros finds after a cold boot comes before any driver change).
/// Why the reads are safe: the monitor word is in the 4 KiB page `bring_up` has read and written at +G#710 on this same boot (mapped, clocked, not trapped), and Linux reads it from the normal world; CAP is the controller's first standard word, which `probe` reads.
/// CCAP (UFSHCI +G#100) is not read: nothing in ferros has read it, and a controller whose CAP has no CRYPTO bit need not have it.
pub fn crypto_line() -> alloc::string::String {
    let kdn = rd(KDN_CONTROL_MONITOR);
    let cap = ferros_hal::ufs::UfsController::new(UFS_BASE).capabilities();
    let on = |b: u32| if b != 0 { "on" } else { "off" };
    alloc::format!("ufs inline crypto as found, read only: HSI2_KDN_CONTROL_MONITOR (G#{KDN_CONTROL_MONITOR:X}) G#{kdn:X}: MKE {} (bit A#0, master keys enabled), DT {} (bit A#1), RDY {} (bit A#2); UFSHCI CAP G#{cap:X}: CRYPTO {} (bit A#28); CCAP not read", on(kdn & 1), on(kdn & 2), on(kdn & 4), on(cap & 1 << 28))
}

/// Power the UFS device back on. ABL's UFS shutdown (reverse-engineered from ripcurrent-16.4-14540574: vendor hook stage 10, called right after it reads the boot image and before it jumps to the kernel) hibernates the link, asserts the device reset, re-purposes the gph5-0 refclk pin and drives gpp0-1 LOW — the flash device is unpowered when ferros starts. Linux's regulator framework turns it back on at probe; ferros never did, which is the whole "device silent at link startup" wall in UFS.md. Measured: gpp0 CON G#2010 (pin 1 output), DAT G#0 at handoff; with DAT bit 1 set, link startup succeeds first try (LS_RES 0, MXGR 4, two RX lanes).
pub fn power_on_device() {
    let con = rd(GPP0);
    wr(GPP0, (con & !(0xF << 4)) | (1 << 4)); // gpp0-1 = output
    wr(GPP0 + 4, rd(GPP0 + 4) | (1 << 1)); // drive high: VCC on
    unsafe { core::arch::asm!("dsb sy") };
    // Let the rail settle before full_init's device reset pulse (the DT gives the fixed regulator no startup delay; 4 ms is generous).
    let freq = crate::platform::cntfrq();
    let t0 = crate::platform::cntpct();
    while crate::platform::cntpct().wrapping_sub(t0) < freq / 250 {
        core::hint::spin_loop();
    }
}

/// The device's VCC off for 1/64 s (gpp0-1 an output, driven low), so the device forgets its link and whatever command it held; `power_on_device` and `full_init` then start it from nothing.
/// The time is the jump's, measured: with VCC off for 1/64 s first, `full_init` brought the disk up on every jump (2026-11-03, 2026-11-04).
fn cut_rail() {
    let con = rd(GPP0);
    wr(GPP0, (con & !(0xF << 4)) | (1 << 4)); // gpp0-1 = output
    wr(GPP0 + 4, rd(GPP0 + 4) & !(1 << 1)); // VCC off
    unsafe { core::arch::asm!("dsb sy") };
    let (freq, t0) = (crate::platform::cntfrq(), crate::platform::cntpct());
    while crate::platform::cntpct().wrapping_sub(t0) < freq / 64 {
        core::hint::spin_loop();
    }
}

/// Which way this boot's link came up (`PATH`; DIAG UFS_PATH), counted from zero.
/// 0: cold, the rail found off or no link found up: power on and `full_init`.
/// 1: the seed's link adopted (`adopt_seed`).
/// 2: the seed started this kernel and its link was not as `adopt_seed` expects: said in the log with the registers read, the rail cut, then cold.
/// 3: the link of the kernel before adopted, on a reload into RAM or a restart from the kernel's own kept copy.
/// 4: a jump with no seed after it (from Android, or a restart from a kept kernel): the rail cut, then cold.
/// 5: a link found up with no seed and no jump did not answer on this kernel's list: `full_init` over it, no cut, as before 2026-12-11.
static PATH: AtomicU32 = AtomicU32::new(0);
/// Why `adopt_seed` refused (DIAG UFS_ADOPT_REFUSED), 0 when it did not or did not run: the `REFUSALS` entry.
static REFUSAL: AtomicU32 = AtomicU32::new(0);
/// The adoption's time and the whole bring-up's, in counter ticks.
static TICKS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// What `adopt_seed` read, kept for the line (`path_line`): words 0 to 11 the controller as found (ferros_hal `list_state`), 12 to 20 the lists' move (`adopt_lists`), 21 to 24 PA_PWRMODE, PA_TXGEAR, PA_RXGEAR and PA_HSSERIES (bit 31 set: the DME_GET failed, its code below), 25 the NOP's OCS and response code, 26 block 0's read (OCS, SCSI status, tries), 27 gpp0's DAT.
static WORDS: [AtomicU32; 28] = [const { AtomicU32::new(0) }; 28];

const REFUSALS: [&str; 10] = [
    "",
    "the device's VCC is off (gpp0 DAT bit 1), which the seed leaves on",
    "the host controller is not enabled (HCE bit 0)",
    "the controller is not ready (HCS bits 0 to 3: device present, both lists ready, UIC ready)",
    "a request list's doorbell is not empty: a command is still in flight, and the seed's are each waited for",
    "a fatal error stands in the interrupt status (IS bits A#11, A#16, A#17, A#18)",
    "the link is not in the fast mode full_init sets (PA_PWRMODE G#11, both gears 4), or the host would not say",
    "the controller did not take the lists' move (a run-stop bit, a base, or HCS read back other than written)",
    "the device did not answer a NOP on this kernel's list within the deadline",
    "block 0 of LU 0 did not read as the protective MBR on this kernel's list",
];

/// IS bits that say the controller or the device has failed (UFSHCI): DFES A#11, HCFES A#16, SBFES A#17, CEFES A#18.
const IS_FATAL: u32 = 1 << 11 | 1 << 16 | 1 << 17 | 1 << 18;
/// The NOP's deadline in `adopt_seed`, in ms: a real deadline, the watchdog's (platform.rs `WDT_COUNT`, 1 s), which is fed right before; the HAL's own second for a NOP would meet the reset instead of the refusal's line.
/// 1/8 of the window: the seed's whole bring-up of this link, its NOPs among it, is about 40 ms (docs/ONE-VAULT.md "Run on husky").
const ADOPT_NOP_MS: u64 = 1 << 7;

/// The link the seed left up, taken over with no reset of the host, the link or the device (owner, 2026-12-11: "adopt the UFS, don't see why not"). NOT RUN ON A DEVICE.
/// What the seed leaves (seed/src/cold.rs `bring_up`, the same `full_init` this kernel's cold path runs, then single commands each waited for): VCC on, the host enabled, the link in HS-G4 series B, fDeviceInit done, LU 0's power-on UNIT ATTENTION taken by its reads, nothing in a doorbell, the link never in hibernate (the seed has no idle path), both request lists based in the seed's own memory and running.
/// What this kernel needs beyond that is the lists in its own memory, and the HSI2 fence on its own pages, which `bring_up` has written before this runs.
/// Every check is of a register read here, each kept for the line; the first that fails is the refusal, and the caller cuts the rail and takes the cold path.
fn adopt_seed(ufs: &ferros_hal::ufs::UfsController) -> Result<(), u32> {
    let put = |k: usize, v: u32| WORDS[k].store(v, Relaxed);
    let dat = rd(GPP0 + 4);
    put(27, dat);
    let s = ufs.list_state();
    for (k, &v) in s.iter().enumerate() {
        put(k, v);
    }
    let [hce, hcs, is, _ie, _, _, utrldbr, _, _, _, utmrldbr, _] = s;
    if dat & (1 << 1) == 0 {
        return Err(1);
    }
    if hce & 1 == 0 {
        return Err(2);
    }
    if hcs & 0xF != 0xF {
        return Err(3);
    }
    if utrldbr != 0 || utmrldbr != 0 {
        return Err(4);
    }
    if is & IS_FATAL != 0 {
        return Err(5);
    }
    // The power mode and gears from the host's own PA attributes, as `diag "ufs link"` reads them on a running link: `full_init` goes on at PWM-G1 when its power mode change fails, here and in the seed, and a slow link adopted would stay slow for the whole session.
    let pa = |a: u32| match ufs.dme_get(a, 0) {
        Ok(v) => v,
        Err(code) => 1 << 31 | (code & 0x7FFF_FFFF),
    };
    let (mode, tx, rx, series) = (pa(0x1571), pa(0x1568), pa(0x1583), pa(0x156A));
    put(21, mode);
    put(22, tx);
    put(23, rx);
    put(24, series);
    if mode != 0x11 || tx != 4 || rx != 4 {
        return Err(6);
    }
    // The lists, to this kernel's memory: the seed's are in pages the fence no longer admits, and in memory this kernel will give out.
    let (utrl, utmrl) = ufs.own_lists();
    let m = ufs.adopt_lists();
    for (k, &v) in m.iter().enumerate() {
        put(12 + k, v);
    }
    let moved = m[0] & 1 == 0 && m[1] & 1 == 0 && m[2] == utrl as u32 && m[3] == (utrl >> 32) as u32 && m[4] == utmrl as u32 && m[5] == (utmrl >> 32) as u32 && m[6] & 1 == 1 && m[7] & 1 == 1 && m[8] & 0xF == 0xF;
    if !moved {
        return Err(7);
    }
    // The device, on this kernel's list and thru this kernel's fence: a NOP with its own deadline, the watchdog fed first so the deadline comes before the reset.
    crate::platform::pet_watchdogs();
    let (ocs, rsp) = ufs.nop_within(ADOPT_NOP_MS);
    put(25, ocs as u32 | (rsp as u32) << 8);
    if ocs != 0 || rsp != 0x20 {
        return Err(8);
    }
    // Block 0, the read the cold path ends on. Four tries as there: a UNIT ATTENTION still waiting on LU 0 answers the first without data.
    crate::platform::pet_watchdogs();
    for tries in 0..4u32 {
        let ocs = ufs.read_block(0);
        put(26, ocs as u32 | (ufs.last_response_status() as u32) << 8 | tries << 16);
        let d = ufs.data_buffer();
        if ocs == 0 && d[0x1FE] == 0x55 && d[0x1FF] == 0xAA {
            return Ok(());
        }
    }
    Err(9)
}

/// Which way this boot's link came up and how long it took, one line for the flash log and `diag boot`; where the seed's link was adopted or refused, every register `adopt_seed` read.
pub fn path_line() -> alloc::string::String {
    let (path, f) = (PATH.load(Relaxed), crate::platform::cntfrq());
    let us = |k: usize| TICKS[k].load(Relaxed) * 1_000_000 / f;
    let w = |k: usize| WORDS[k].load(Relaxed);
    let read = || {
        alloc::format!(
            "gpp0 DAT G#{:X}; HCE G#{:X} HCS G#{:X} IS G#{:X} IE G#{:X}; transfer list base G#{:X}_{:08X} doorbell G#{:X} run G#{:X}; task list base G#{:X}_{:08X} doorbell G#{:X} run G#{:X}; power mode G#{:X} gear tx G#{:X} rx G#{:X} series G#{:X}; the move: run bits after the stop G#{:X} G#{:X}, bases G#{:X}_{:08X} G#{:X}_{:08X}, run bits G#{:X} G#{:X}, HCS G#{:X}; NOP G#{:X} (OCS, response code G#20 above it); block 0 G#{:X} (OCS, SCSI status, tries before)",
            w(27), w(0), w(1), w(2), w(3), w(5), w(4), w(6), w(7), w(9), w(8), w(10), w(11), w(21), w(22), w(23), w(24), w(12), w(13), w(15), w(14), w(17), w(16), w(18), w(19), w(20), w(25), w(26)
        )
    };
    match path {
        1 => alloc::format!("ufs: the seed's link adopted, no reset and no cut, the lists moved to this kernel's memory: A#{} us for the fence, the checks, the move, the NOP and block 0's read; as read: {}", us(1), read()),
        2 => alloc::format!("ufs: the seed's link NOT adopted: {} (found in A#{} us; words after the failed check were not read and show 0); the rail cut for 1/64 s and the link brought up cold, A#{} us in all; as read: {}", REFUSALS[REFUSAL.load(Relaxed) as usize], us(0), us(1), read()),
        3 => alloc::format!("ufs: no seed handed this kernel its link: the link of the kernel before adopted, the transfer list rebased, A#{} us", us(1)),
        4 => alloc::format!("ufs: a jump with no seed after it: the rail cut for 1/64 s and the link brought up cold, A#{} us", us(1)),
        5 => alloc::format!("ufs: a link found up with no seed before it did not answer on this kernel's list: brought up again with no cut, A#{} us", us(1)),
        _ => alloc::format!("ufs: no seed handed this kernel a link and none was found up: power on and the link brought up cold, A#{} us", us(1)),
    }
}

/// `PATH` and `REFUSAL` for the exit report (DIAG UFS_PATH, UFS_ADOPT_REFUSED), and the adoption's and the whole bring-up's microseconds (UFS_ADOPT_US, UFS_BRING_UP_US).
pub fn path_words() -> [u32; 4] {
    let f = crate::platform::cntfrq();
    [PATH.load(Relaxed), REFUSAL.load(Relaxed), (TICKS[0].load(Relaxed) * 1_000_000 / f) as u32, (TICKS[1].load(Relaxed) * 1_000_000 / f) as u32]
}

/// The boot's UFS bring-up for real use: DMA path open, then the seed's link adopted where the seed started this kernel, else VCC on and full_init, then one read to consume the power-on UNIT ATTENTION. Returns whether the device answers block reads (link up, NOP and LBA 0 read OK).
pub fn bring_up() -> bool {
    let t0 = crate::platform::cntpct();
    let up = bring_up_inner(t0);
    TICKS[1].store(crate::platform::cntpct().wrapping_sub(t0), Relaxed);
    up
}

fn bring_up_inner(t0: u64) -> bool {
    // UFS DMAs only into ferros's own buffers (`.bss.dma`, inside the window the fence allows).
    // On a link the seed left up this replaces the seed's fence (its own UFS pages alone) while nothing is in a doorbell; `adopt_seed` reads the doorbells before it sends anything.
    crate::s2mpu::fence();
    wr(0x1302_0710, rd(0x1302_0710) & !0x3); // non-coherent DMA (ferros does explicit cache maintenance)
    unsafe { core::arch::asm!("dsb sy") };
    let ufs = ferros_hal::ufs::UfsController::new(UFS_BASE);
    let answers = |ufs: &ferros_hal::ufs::UfsController| {
        for _ in 0..4 {
            if ufs.read_block(0) == 0 {
                let d = ufs.data_buffer();
                if d[0x1FE] == 0x55 && d[0x1FF] == 0xAA {
                    return true;
                }
            }
        }
        false
    };
    if crate::platform::seed_handed_over() {
        // The seed started this kernel: the link is the seed's own, brought up from a rail it found off or cut itself, whatever ran before the seed (Android before a jump, a kernel before a restart), so the jump's rule below has nothing left to guard against.
        // A reset between this line and the next names the adoption as where the boot died; the boot after it comes thru the bootloader.
        crate::platform::pstore(b"ferros: UFS: the seed started this kernel: adopting its link\n");
        let r = adopt_seed(&ufs);
        TICKS[0].store(crate::platform::cntpct().wrapping_sub(t0), Relaxed);
        match r {
            Ok(()) => {
                PATH.store(1, Relaxed);
                crate::platform::pstore(b"ferros: UFS: the seed's link adopted\n");
                return true;
            }
            Err(why) => {
                // Not as expected: said (here, and in the flash log once it is up, with every register read), and never adopted in part. The rail is cut before the cold path: `full_init` over a live link with no cut lost a command minutes later, every time (2026-10-23).
                PATH.store(2, Relaxed);
                REFUSAL.store(why, Relaxed);
                crate::platform::pstore(b"ferros: UFS: the seed's link NOT adopted: ");
                crate::platform::pstore(REFUSALS[why as usize].as_bytes());
                crate::platform::pstore(b"; the device's VCC cut, then full init\n");
                cut_rail();
            }
        }
    } else if crate::platform::jumped() {
        // After the jump from Android the live link is Android's, and adopting it cost four 4 s timeouts (COLD_UFS_MS ~16200: the screen held Android's last frame that long) twice on 2026-11-03: once with a command of Android's still in the doorbell (the camera writing), once with the doorbell empty (the link most likely in Android's hibernate). The full init below takes 45 ms and brought the disk up both times, so a jump always takes it.
        // And the device's rail cut first (owner, 2026-11-04: the jump is a killswitch — "if it's mid command, hit it on the fucking head with a crowbar or kill the rails"): Android's last command never completes and nothing it left in the device survives into ferros. VCC off for 16 ms (gpp0-1 low), then the cold path below: VCC on, the host reset, the device's reset pulse, the link from scratch.
        // Only a jump with no seed after it comes here since 2026-12-11: a seed between the jump and this kernel has made that cut itself (seed/src/cold.rs, its stage G#27), and its link is adopted above.
        PATH.store(4, Relaxed);
        crate::platform::pstore(b"ferros: UFS: a jump with no seed after it: the device's VCC cut, then full init (nothing of the system before adopted)\n");
        cut_rail();
    } else if rd(GPP0 + 4) & (1 << 1) != 0 && ufs.link_is_up() {
        // A link already up (a RELOAD: the previous generation brought it up) is adopted — our own transfer list on it, proven by the block read — not reset. full_init on a live link came up and served the shell's first reads, then lost a command minutes later, every time (2026-10-23); the Linux handoff always adopted its link this way.
        // Only when the device is powered — gpp0-1 high, which only a previous generation of ferros does; ABL leaves HCE and the link bits set over a hibernated, unpowered device, and adopting that cost four 1 s timeouts on every cold boot (2026-10-23).
        ufs.init_transfer_list();
        if answers(&ufs) {
            PATH.store(3, Relaxed);
            return true;
        }
        PATH.store(5, Relaxed);
    }
    power_on_device();
    let rep = ufs.full_init();
    if rep.fail_step != 0 && rep.nop_ocs != 0 {
        return false;
    }
    answers(&ufs)
}
