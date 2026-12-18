//! Board values: husky (Pixel 8 Pro, Tensor G3). Every number the seed is built with for one board is here and nowhere else.
//! Each is a board value: a second board is a second copy of this file's numbers, never a number discovered at run time.
//! None of them has been proven by a seed running on a device (docs/SEED.md "As built").

use ferros_seedcore::Geometry;

/// Board value: where the bootloader loads the boot image and enters it, and where the kernel is linked to run (kernel/aarch64-pixel8.ld): DRAM base plus the image header's text offset.
pub const LOAD: usize = 0x8008_0000;

/// Board value: the root ring's geometry, which the engine is given at genesis and at every open and the seed must be built with (docs/RING.md "The root ring").
/// The smallest: two erase blocks of one page, what managed flash uses. The Pro's own number is the owner's to give (docs/ONE-VAULT.md open item 7).
pub const ROOT_GEOMETRY: Geometry = Geometry::SMALLEST;

/// Board value: the GPT name of the ferros partition on LU 0. Its first block and its length are read from the table at every boot (the installer carves it wherever a device's userdata leaves it); its two halves are its length halved, rounded down.
pub const PARTITION: &[u8] = b"ferros";

/// Board value: the UFS host controller (zuma `ufs@13200000`).
pub const UFS: usize = 0x1320_0000;

/// Board value: the S2MPU in front of the HSI2 block's bus masters, UFS among them (zuma-s2mpu.dtsi `s2mpu_s0_hsi2`). The bootloader leaves it on.
pub const S2MPU_HSI2: usize = 0x131F_0000;

/// Board value: the HSI2 system register that makes UFS's DMA non-coherent (bits 0 and 1 cleared), as the kernel's cold bring-up sets it (kernel/src/cold_ufs.rs).
pub const SYSREG_UFS_DMA: usize = 0x1302_0710;

/// Board value: GPIO bank gpp0 (zuma pinctrl@10840000): CON at +0, four bits a pin; DAT at +4. Pin 1 switches the UFS device's VCC rail, which the bootloader leaves off.
pub const GPP0: usize = 0x1084_0000;

/// Board value: the 2 MiB blocks of registers the seed's map makes reachable, as Device memory (map.rs); a register outside them is a fault.
/// G#1080_0000: gpp0 (`GPP0`).
/// G#1300_0000: the HSI2 clock unit (G#1300_2110 and G#1300_30C4, read by `full_init`), the HSI2 system register (`SYSREG_UFS_DMA`), gph5 (G#1306_0000, the device's reset pad, set by `full_init`), the HSI2 S2MPU (`S2MPU_HSI2`, with its tables' registers up to G#131F_5000).
/// G#1320_0000: the UFS host controller (`UFS`), its vendor registers (G#1320_1100), its M-PHY (G#1320_4000) and UniPro (G#1328_0000), as crates/hal/src/ufs_cal.rs `base` names them.
/// G#1540_0000: the always-on pin bank (`GPA4_DAT`, `GPA6_DAT`), read for the kill chord (kill.rs) and by the crash vector's loop; nothing else in the block is touched.
pub const DEVICE_BLOCKS: [usize; 4] = [0x1080_0000, 0x1300_0000, 0x1320_0000, 0x1540_0000];

/// Board value: the kill chord's two pins on the always-on bank (zuma pinctrl@154d0000; kernel/src/killswitch.rs, hv/src/main.rs `chord`): volume down is gpa4 pin 1, volume up gpa6 pin 2, each read in its bank's DAT word, 0 when pressed.
pub const GPA4_DAT: usize = 0x154D_0084;
pub const GPA6_DAT: usize = 0x154D_00A4;
pub const VOL_DOWN_PIN: u32 = 1;
pub const VOL_UP_PIN: u32 = 2;

/// Board value: the two cluster watchdogs (the Exynos s3c2410 block: WTCON +0, WTCNT +8), read once as found (log.rs `entry`) and never written by the seed.
pub const WATCHDOGS: [usize; 2] = [0x1006_0000, 0x1007_0000];

/// Board value: Android's pstore console ring (ramoops, 2 MiB at G#FD3F_F000): the log the kernel and the hv write and that survives a warm reset (kernel/src/platform.rs `pstore`).
pub const PSTORE: usize = 0xFD3F_F000;
pub const PSTORE_ROOM: u32 = 0x20_0000 - 12;

/// Board value: the seed's own block in the report page (G#FD60_0000, DRAM that survives a warm reset): sixteen words from G#FD60_0800, which nothing else in the tree writes, but for two bits of the stage word, both the hv's gate's: bit A#32 once it has acted on a halt word found there (hv/src/gate.rs `seed_halted`), and bit A#33 as it starts the packed image (`start_ferros`), which the seed's first instruction overwrites with the whole word, so a word that still has it is from a run before that gate's pass.
/// The kernel reads the block at its entry and writes nothing there (kernel/src/platform.rs `seed_report_read`).
/// The page's users, by offset, as the tree stood on 2026-12-10 (grep `FD60_0`, `RAMOOPS_RESULT` and the hv's `REPORT`); a word added to the page is added to this list:
/// +G#000 to +G#180: the kernel's result block (kernel/src/platform.rs `RAMOOPS_RESULT`, shim.rs, vault_boot.rs, service.rs), with the hv's crumbs in it from +G#40 to +G#E0 (hv/src/main.rs `report`).
/// +G#100 to +G#180: the kernel's notes and the boot before's (platform.rs `NOTES`), and the hv's per-core words (hv/src/main.rs `REPORT + 0x100`).
/// +G#180 to +G#210: each core's last register access and the boot before's (platform.rs `MMIO_NOTES`).
/// +G#200 to +G#240: the hv's per-core entry words (hv/src/main.rs `REPORT + 0x200`).
/// +G#240, +G#248: the kernel's mark trail and the session before's (platform.rs `MARK_TRAIL`).
/// +G#250, +G#258: the reset scrub's count and time (platform.rs).
/// +G#260 to +G#2C0: the stall record and the boot before's (platform.rs `STALL`).
/// +G#2C0, +G#2C8: the handover stamp (platform.rs `HANDOVER_STAMP`, written by the hv's jump too).
/// +G#2D0, +G#2D8: the boot span and the door's mark (kernel/src/checklist.rs `SPAN_AT`, `INSTALLED_AT`).
/// +G#400 to +G#4C8: each core's last crumb and the boot before's (platform.rs `CORE_CRUMB_LAST`).
/// +G#800 to +G#880: the seed (this block); the hv's gate reads its last word, marks a halt word seen and marks the word as from before its pass; the kernel reads all sixteen at its entry.
/// +G#880 to +G#900: the seed's entry words (`ENTRY`), written by the seed alone and read by nothing in the tree: a host reads them (`ferros-bridge read FD600800 100` takes both blocks).
/// +G#CC8 to +G#D00: the hv's jump words (hv/src/main.rs `JUMP_WORDS`).
/// +G#B00, +G#B80, +G#C00, +G#C80, a word a core each: the workers' progress and arrivals after a jump (platform.rs) and the hv core's trace (hv/src/main.rs `TRACE`).
/// +G#D00 to +G#E00: the hv core's counters (hv/src/main.rs `STATS`, read by platform.rs).
/// +G#E00 to +G#F28: the hv's UFS firewall counters (hv/src/main.rs `UFS_STATS`).
/// +G#F00, +G#F08: the kernel's reset steps (platform.rs), inside the firewall counters' words G#20 and G#21.
/// +G#F40 to +G#FC0: the hv's suspend trail, sixteen words (hv/src/main.rs `SUSP`).
/// +G#FC0, +G#FC8: the syndrome and the address of an unexpected trap in the hv (hv/src/main.rs `hv_unexpected`).
/// +G#FD0: the hv's stage trail (hv/src/main.rs `STAGE_TRAIL`); +G#FD8: the hv's entry marks.
/// +G#FE8, +G#FF0, +G#FF8: the gate's one-shot words (hv/src/gate.rs).
/// The pages above it hold the kernel's panic and fault records (+G#1000, +G#1400) and the hv's oracle mark (+G#FF00).
pub const REPORT_BLOCK: usize = 0xFD60_0800;

/// Board value: the times of the stages a boot passes, A#12 words from the block's first (log.rs `stage`).
pub const TIMES: usize = REPORT_BLOCK;
/// How many stage times the block has room for.
pub const TIMES_WORDS: usize = 12;

/// Board value: the syndrome of the last SError the seed took (main.rs `take_serror`), G#5EED_A000 above it: the word after the times.
pub const SERROR: usize = REPORT_BLOCK + 0x60;

/// Board value: the syndrome and the faulting address when a vector is taken (main.rs, the crash stage): the two words below the stage word.
pub const CRASH: usize = REPORT_BLOCK + 0x68;

/// Board value: the seed's stage word, the block's last.
/// The hand-written stores (main.rs's stub and vectors, map.rs `off_and_jump`) build these addresses from their two 16-bit halves, taken from these constants.
pub const STAGE: usize = REPORT_BLOCK + 0x78;

/// Board value: what the seed found as it was entered and what the flash's bring-up answered, sixteen words after the block above (log.rs `entry`, `word`), every one written anew by each run of the seed:
/// 0 the counter (CNTPCT) at the seed's first instruction; 1 MPIDR_EL1, the core it runs on; 2 SCTLR_EL2, 3 HCR_EL2 and 4 CPTR_EL2 as found (0 where the seed was not entered at EL2; CPTR before the stub cleared TFP); 5 DAIF as the stub left it, PAN (bit A#22) and the level (bits 3:2) as found;
/// 6 and 7 the two cluster watchdogs as found, WTCON in the low half and WTCNT in the high (read only where the MMU was found off);
/// 8 gpp0 as found, CON low and DAT high (DAT bit 1: the flash's rail); 9 `full_init`'s steps low and its failed step high; 10 its NOP status low and its link startup tries high; 11 the commands the driver gave up waiting for, written at a halt and before the jump to a kernel; 12 to 15 not used.
pub const ENTRY: usize = REPORT_BLOCK + 0x80;
pub const ENTRY_WORDS: usize = 16;

// The stage word's address is built by a `movz` and one `movk`, and the crash words are stored at -16 from it: both hold only for an address below 2^32 with the crash words right under the stage word.
const _: () = assert!(STAGE as u64 >> 32 == 0 && SERROR as u64 >> 32 == 0 && CRASH + 16 == STAGE && TIMES + 8 * TIMES_WORDS == SERROR);
// The entry words follow the stage word in the same page, which is the one page of its block the seed's map makes reachable (map.rs `REPORT`).
const _: () = assert!(ENTRY == STAGE + 8 && (ENTRY + 8 * ENTRY_WORDS - 1) >> 12 == STAGE >> 12);
// The crash vector's loop builds `GPA4_DAT` from two 16-bit halves and reads `GPA6_DAT` at an offset from it.
const _: () = assert!(GPA4_DAT as u64 >> 32 == 0 && GPA6_DAT > GPA4_DAT && GPA6_DAT - GPA4_DAT < 0x1000);
