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
pub const DEVICE_BLOCKS: [usize; 3] = [0x1080_0000, 0x1300_0000, 0x1320_0000];

/// Board value: Android's pstore console ring (ramoops, 2 MiB at G#FD3F_F000): the log the kernel and the hv write and that survives a warm reset (kernel/src/platform.rs `pstore`).
pub const PSTORE: usize = 0xFD3F_F000;
pub const PSTORE_ROOM: u32 = 0x20_0000 - 12;

/// Board value: the seed's stage word, in the report page that survives a warm reset (G#FD60_0000), beside the hv's entry marks at +G#FD8.
/// The two words below it (G#FD60_0FC0 and G#FD60_0FC8) take the syndrome and the faulting address when a vector is taken (main.rs, the crash stage).
/// None of the three is known to be free of every other use: to be checked on the device.
pub const STAGE: usize = 0xFD60_0FD0;

/// Board value: the times of the stages a boot passes, A#12 words in the same page from G#FD60_0F60 up to the crash words (log.rs `stage`).
/// Read on husky 2026-12-10 before the seed wrote there: all ones with decayed bits, so nothing else had written them since power on.
pub const TIMES: usize = 0xFD60_0F60;

/// Board value: the syndrome of the last SError the seed took (main.rs `take_serror`), G#5EED_A000 above it, in the same page.
pub const SERROR: usize = 0xFD60_0F58;
