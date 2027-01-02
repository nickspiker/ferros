//! Which board ferros runs on (owner, 2026-11-05: "Board split, yes plz!"): husky (Pixel 8 Pro) or akita (Pixel 8a), both Tensor G3 (zuma), told apart by the root `model` of the device tree ABL hands over ("ZUMA AKITA MP board based on ZUMA" on the 8a; docs/BOARDS.md). Read at entry, before anything board-specific runs.
//!
//! What differs and what it changes:
//! - DRAM: husky 12 GB, top at G#B_0000_0000; akita 8 GB, top at G#A_0000_0000. The hv's high RAM (its gate mark at G#A_FFFF_FF10, the jump's mailbox and entropy pool just under it) exists on husky only: on akita those reads would land past the end of DRAM.
//! - akita boots storage-off until its per-unit partitions (persist, efs, efs_backup, devinfo, mfg_data) are backed up: no UFS power-up, no flash log, no vault, no slot marks, no init (every driver process assumes husky's panel, touch and rails); its USB process starts straight from the kernel's embedded rescue capsule.
//! - The same on both (from akita's own device tree, 2026-11-05): the keys (vol down gpa4-1, vol up gpa6-2, power gpa4-0), the UFS VCC enable (gpp0-1), the eUSB repeater (hsi2c, address G#3E), the low 2 GB's carve-outs.
use core::ptr::read_volatile;
use core::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Board {
    Husky = 0,
    Akita = 1,
    /// Pixel 9 Pro XL, Tensor G4 (zumapro), in bring-up since 2026-12-15: "ZUMA PRO KOMODO MP board based on ZUMA PRO".
    /// From its own Android's device tree, the same as husky: the GIC, the cluster watchdogs, the PMU and its reboot word (G#1546_0810), the RAM log (G#FD3F_F000) and the debug-snapshot header (G#D810_0000). Different: 8 cores (4, 3 and 1), 16 GB with the high RAM to G#C_0000_0000.
    /// Nothing past its last checked step runs on it (`probe`): every later step still assumes husky's cores, memory, charger and rails.
    Komodo = 2,
}

static BOARD: AtomicU8 = AtomicU8::new(Board::Husky as u8);

/// The board, as `detect` found it (husky until then, and on a boot with no device tree).
pub fn get() -> Board {
    match BOARD.load(Ordering::Relaxed) {
        1 => Board::Akita,
        2 => Board::Komodo,
        _ => Board::Husky,
    }
}

pub fn akita() -> bool {
    get() == Board::Akita
}

pub fn komodo() -> bool {
    get() == Board::Komodo
}

/// The board's name in a log line.
pub fn name() -> &'static str {
    match get() {
        Board::Husky => "husky",
        Board::Akita => "akita",
        Board::Komodo => "komodo",
    }
}

/// Where the side keys sit, in panel rows (top and bottom, inclusive), measured with `display ruler`: the row beside each key's edge read off the binary ruler. The gate's marks are made from these (ready.rs).
#[derive(Clone, Copy)]
pub struct Keys {
    pub power: (usize, usize),
    /// The volume rocker: up is its upper half, down its lower half.
    pub rocker: (usize, usize),
}

pub fn keys() -> Keys {
    match get() {
        // Measured by the owner, 2026-11-06.
        Board::Akita => Keys { power: (629, 797), rocker: (932, 1271) },
        // Measured by the owner, 2026-11-06 (the hv's gate.rs carries the same).
        // komodo's are not measured: husky's until they are (nothing draws them before komodo's last checked step).
        Board::Husky | Board::Komodo => Keys { power: (933, 1124), rocker: (1279, 1660) },
    }
}

/// The hv's reserved 64 MiB (ferros_hv main.rs HV_BASE, the same per-board choice there): husky's the last of its 12 GB; akita's at G#9_0000_0000, since on its August boot chain the top of DRAM hangs the core that touches it at the handoff (2026-11-06), even a read. The words the hv leaves for ferros sit at fixed offsets in it.
pub fn hv_base() -> usize {
    if akita() { 0x9_0000_0000 } else if komodo() { 0xB_FC00_0000 } else { 0xA_FC00_0000 }
}
/// The hv's gate mark ("GATEFORR", then its telemetry word), in its report page (ferros_hv gate.rs GATE_MARK_ADDR).
pub fn hv_gate_mark() -> usize {
    hv_base() + 0x3FF_FF10
}
/// The jump's mailbox: one 32-byte slot per core (ferros_hv hvcore::MAILBOX).
pub fn hv_mailbox() -> usize {
    hv_base() + 0x3FE_0000
}
/// The firmware TRNG's words the hv drew before the jump (ferros_hv hvcore::TRNG_POOL).
pub fn hv_trng_pool() -> usize {
    hv_base() + 0x3E0_0000
}

/// A RELOAD's tag (x0 = generation << 1 | 1) with this bit set: the kernel that reloaded ran on akita. Bit 63, far above any generation.
pub const RELOAD_AKITA: u64 = 1 << 63;

/// The board from the device tree at `dtb` (ABL's x0): akita when the root `model` says AKITA. A RELOAD's tag (an odd x0) or no tree keeps what is set.
/// MMU off, the tree in Device memory: aligned 32-bit and single-byte volatile loads only (an ordinary slice compare can become a wide unaligned load, and that faults on Device memory), and only the root node's own properties are looked at, which come before its first child.
pub fn detect(dtb: u64) {
    // A RELOAD from akita says so in its tag (service.rs builds it): the reloaded kernel has no tree, and husky's frame map names DRAM akita does not have (frames.rs).
    if dtb & 1 == 1 && dtb & RELOAD_AKITA != 0 {
        BOARD.store(Board::Akita as u8, Ordering::Relaxed);
        return;
    }
    if dtb == 0 || dtb & 3 != 0 {
        return;
    }
    let base = dtb as usize;
    let be = |o: usize| u32::from_be(unsafe { read_volatile((base + o) as *const u32) });
    let byte = |a: usize| unsafe { read_volatile(a as *const u8) };
    // WHY the checks: x0 is whatever started us; a wrong pointer must leave the board as it is, not walk random memory.
    if be(0) != 0xD00D_FEED {
        return;
    }
    let total = be(4) as usize;
    let (st, ss) = (be(8) as usize, be(12) as usize);
    if total < 40 || total > 16 << 20 || st >= total || ss >= total {
        return;
    }
    // The root: FDT_BEGIN_NODE, its empty name padded to four bytes, then its properties.
    let mut p = st;
    if be(p) != 1 {
        return;
    }
    p += 8;
    while p + 12 <= total {
        match be(p) {
            // A property: its length, its name's offset, its value.
            3 => {
                let (len, name) = (be(p + 4) as usize, be(p + 8) as usize);
                let v = base + p + 12;
                let is_model = ss + name + 6 <= total && (0..6).all(|k| byte(base + ss + name + k) == b"model\0"[k]);
                if is_model {
                    // WHY `len >= w.len()`: the range below is `0..=len - w.len()`, and a model shorter than the word would wrap it.
                    let has = |w: &[u8]| len >= w.len() && (0..=len - w.len()).any(|k| (0..w.len()).all(|j| byte(v + k + j) == w[j]));
                    if has(b"AKITA") {
                        BOARD.store(Board::Akita as u8, Ordering::Relaxed);
                    } else if has(b"KOMODO") {
                        BOARD.store(Board::Komodo as u8, Ordering::Relaxed);
                    }
                    return;
                }
                p += 12 + ((len + 3) & !3);
            }
            // FDT_NOP: skip.
            4 => p += 4,
            // The root's first child, or anything else: its own properties are over.
            _ => return,
        }
    }
}

/// akita bring-up, `FERROS_PROBE=<n>` builds only: at checkpoint `n`, back into the bootloader (platform::reboot_to_bootloader: the mode stamped through EL3, then the cluster watchdogs fired; fastboot about 20 s later). Until akita's USB comes up there is no other way out of it, and the host sees the one bit as fastboot coming back or not: the boot reached `n`, and (on akita only) the board was told right. A build without the variable never takes it.
pub fn probe(n: u32) {
    let want = option_env!("FERROS_PROBE").and_then(|s| s.parse::<u32>().ok());
    // A probe also fires for its sub-probes (71 and 72 in a FERROS_PROBE=7 build): every way out of a step answers.
    if akita() && want.is_some_and(|w| w == n || (n >= 10 && w == n / 10)) {
        crate::platform::pstore(b"ferros: akita probe reached, to the bootloader\n");
        crate::platform::reboot_to_bootloader();
    }
    // komodo stops at the probe its build names, as akita does. Until 2027-01-01 a build that named none stopped at the first one it met, a guard from its bring-up: every step is past checking there now, and two kernels built plainly that day were each tried once by the seed and sent the device to the bootloader.
    if komodo() && want.is_some_and(|w| w == n || (n >= 10 && w == n / 10)) {
        crate::platform::pstore(b"ferros: komodo probe reached, to the bootloader\n");
        crate::platform::reboot_to_bootloader();
    }
}

/// Whether the kernel moves onto the Cortex-X3 (x3.rs): every build unless `FERROS_X3=0`, husky since 2026-10-22 and akita since 2026-11-06. akita stayed on CPU0 that morning on a misreading: the "never came back from the hop" was read from probe 5, which a successful hop never reaches (CPU0 parks), while three other faults could stop its boot; its X3 probe looked dead too, but only because the probe's completion word never matched (x3.rs). With those fixed, the hop works there: the service on the X3 at ~2.9 GHz, the vault, the store and `reboot fastboot` checked.
pub fn x3() -> bool {
    option_env!("FERROS_X3") != Some("0")
}

/// The big core by MPIDR Aff1, the one the kernel moves to (x3.rs): husky's and akita's Cortex-X3 is their ninth core (8, affinity G#800), komodo's Cortex-X4 its eighth (7, affinity G#700, after four A520s and three A720s).
pub fn big() -> usize {
    if komodo() { 7 } else { 8 }
}

/// The worker that takes the boot's one-shot job (smp.rs `early`): the last middle core, the one under the big core (husky 7, komodo 6).
pub fn early_core() -> usize {
    big() - 1
}

/// A log line built on the stack, for the places that cannot take the heap's lock (a watchdog pet, a worker catching a stall).
pub struct Line(pub [u8; 1 << 10], pub usize);
impl core::fmt::Write for Line {
    fn write_str(&mut self, t: &str) -> core::fmt::Result {
        // WHY the test: the line is as long as its words make it and the buffer is fixed; what does not fit is dropped, where an unchecked copy would write past the array.
        if self.1 + t.len() <= self.0.len() {
            self.0[self.1..self.1 + t.len()].copy_from_slice(t.as_bytes());
            self.1 += t.len();
        }
        Ok(())
    }
}

/// komodo bring-up, `FERROS_PROBE=<1000 + n>` builds only: the boot runs on past every probe, and `n` seconds after the first pet the watchdogs are petted no more (platform.rs `pet_watchdogs`), so the chip resets warm into Android with the session's lines in the RAM log.
/// WHY a clock: komodo has no way back yet but the cable (no chord, no USB link proven), and a session that ran on needs the owner's hands on the keys (the first free run, 2026-12-15, stayed up past 8 minutes with no USB); this is the bring-up harness's way out, never a part of a boot that ships.
/// In the pet and not the service loop: that run's loop never came back to a check placed in it, while something went on petting.
pub fn probe_spent() -> bool {
    static SINCE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    let Some(w) = option_env!("FERROS_PROBE").and_then(|s| s.parse::<u64>().ok()) else { return false };
    if w < 1000 || !komodo() {
        return false;
    }
    let now = crate::platform::cntpct();
    let since = match SINCE.compare_exchange(0, now, core::sync::atomic::Ordering::Relaxed, core::sync::atomic::Ordering::Relaxed) {
        Ok(_) => now,
        Err(s) => s,
    };
    let spent = now.wrapping_sub(since) > (w - 1000) * crate::platform::cntfrq();
    // Once, as the time runs out: where every core last was, for the log the reset keeps (each core's last eight crumbs, the newest by its count, with ms before now).
    static SAID: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    if spent && !SAID.swap(true, core::sync::atomic::Ordering::Relaxed) {
        use core::fmt::Write;
        use core::sync::atomic::Ordering::Relaxed;
        // On the stack, not the heap: the pet runs wherever the watchdogs are petted, the heap's lock held or not.
        let mut s = Line([0; 1 << 10], 0);
        let _ = s.write_str("ferros: komodo ran its time; crumbs by core (newest first, G#crumb@ms before):");
        let f = crate::platform::cntfrq() / 1000;
        for (c, p) in crate::platform::CORE_CRUMBS.iter().enumerate() {
            let n = p[2 * crate::platform::CORE_CRUMB_N].load(Relaxed) as usize;
            if n == 0 {
                continue;
            }
            let _ = write!(s, " c{c}:");
            for back in 1..=crate::platform::CORE_CRUMB_N {
                let k = n.wrapping_sub(back) & (crate::platform::CORE_CRUMB_N - 1);
                let _ = write!(s, " {:X}@{}", p[2 * k].load(Relaxed), now.wrapping_sub(p[2 * k + 1].load(Relaxed)) / f);
            }
        }
        let _ = s.write_str("\n");
        crate::platform::pstore(&s.0[..s.1]);
    }
    spent
}

/// akita bring-up, `FERROS_PROBE=<n>` builds only: at log checkpoint `n`, a plain reset (PSCI), not the bootloader. ABL boots slot a again and counts its retries down, then falls back to slot b's Android, which shows the RAM log of the last ferros session (/sys/fs/pstore; tools/husky-pstore.sh): the flash log's lines and the processes' consoles up to here, read without hands.
pub fn probe_log(n: u32) {
    let want = option_env!("FERROS_PROBE").and_then(|s| s.parse::<u32>().ok());
    if akita() && want.is_some_and(|w| w == n || (n >= 10 && w == n / 10)) {
        crate::platform::pstore(alloc::format!("ferros: akita log probe {n}, reset\n").as_bytes());
        crate::platform::reboot();
    }
}

/// akita bring-up, `FERROS_PROBE=<n>` builds only: at checkpoint `n` the watchdogs stop being petted and the boot goes on as it would. Whatever follows writes its lines to the RAM log; when the watchdog runs out the chip resets warm, ABL counts slot a's retries down and falls back to slot b's Android, and the log of the last session is there to read (/sys/fs/pstore). For the steps that hang rather than fail: no clock here, the hardware watchdog ends it.
pub fn probe_starve(n: u32) {
    if akita() && option_env!("FERROS_PROBE").and_then(|s| s.parse::<u32>().ok()) == Some(n) {
        crate::platform::pstore(alloc::format!("ferros: akita probe {n}: the watchdogs left unpetted from here\n").as_bytes());
        crate::platform::starve_watchdogs();
    }
}

/// What the hv keeps for ferros's restart (ferros_hv hvcore `keep`, on both its paths): the packed image, ABL's device tree with its initrd range pointed at `LOW_BOOTCONFIG`, the bootconfig, and the record that says they are whole ([magic "FERROSK1", the image's length, the bootconfig's length]).
/// "FERROSK1" since 2026-12-11: an hv that writes it writes or zeroes the record at every boot that goes to ferros, on every build. "FERROSKP", which only FERROS_HV_CORE builds wrote, is no longer taken: a record such an hv left in DRAM would outlive a warm reset into a boot whose hv kept nothing, and be read as this boot's.
pub fn hv_kept_image() -> usize {
    hv_base() + 0x300_0000
}
pub fn hv_kept_dtb() -> usize {
    hv_base() + 0x3C0_0000
}
pub fn hv_kept_bootconfig() -> usize {
    hv_base() + 0x3D0_0000
}
pub fn hv_kept_record() -> usize {
    hv_base() + 0x3D8_0000
}
pub const HV_KEPT_MAGIC: u64 = 0x314B_534F_5252_4546;
/// The image's room in the hv's reservation (ferros_hv JUMP_IMAGE_MAX), and where the jump puts the bootconfig for ferros (ferros_hv LOW_BOOTCONFIG).
pub const HV_KEPT_IMAGE_MAX: usize = 0xC0_0000;
pub const LOW_BOOTCONFIG: usize = 0x8004_0000;
