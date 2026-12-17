//! UFS (Universal Flash Storage) host controller driver.
//!
//! Talks to the UFSHCI v3.0 controller on Pixel 8 (zuma, base G#1320_0000).
//! ABL initializes the controller, but its handoff state does not process host transfer requests (UFS.md) — `full_init()` re-initializes the controller from HCE reset: vendor config, M-PHY/UNIPRO calibration (see `ufs_cal`), DME_LINKSTARTUP, device init, and a power-mode change to HS-G4.
//!
//! ## Architecture
//!
//! UFSHCI uses a Transfer Request List (array of UTRDs in DRAM). Each UTRD points to a UCD (Command Descriptor) containing:
//!   - Command UPIU (SCSI CDB or Query request)
//!   - Response UPIU (filled by device)
//!   - PRDT (scatter-gather for data)
//!
//! To send a command: fill UTRD+UCD, ring doorbell, poll for completion.

/// UFSHCI register offsets from base address.
#[allow(dead_code)]
mod regs {
    pub const CAP: usize = 0x00;        // Controller Capabilities
    pub const VER: usize = 0x08;        // Version
    pub const IS: usize = 0x20;         // Interrupt Status (W1C)
    pub const IE: usize = 0x24;         // Interrupt Enable
    pub const HCS: usize = 0x30;        // Host Controller Status
    pub const HCE: usize = 0x34;        // Host Controller Enable
    pub const UTRLBA: usize = 0x50;     // Transfer Request List Base (low)
    pub const UTRLBAU: usize = 0x54;    // Transfer Request List Base (high)
    pub const UTRLDBR: usize = 0x58;    // Transfer Request List Doorbell
    pub const UTRLCLR: usize = 0x5C;    // Transfer Request List Clear
    pub const UTRLRSR: usize = 0x60;    // Transfer Request List Run-Stop
    pub const UTMRLBA: usize = 0x70;    // Task Mgmt Request List Base (low)
    pub const UTMRLBAU: usize = 0x74;   // Task Mgmt Request List Base (high)
    pub const UTMRLDBR: usize = 0x78;   // Task Mgmt Request List Doorbell
    pub const UTMRLRSR: usize = 0x80;   // Task Mgmt Request List Run-Stop
    pub const UICCMD: usize = 0x90;     // UIC Command
    pub const UCMDARG1: usize = 0x94;
    pub const UCMDARG2: usize = 0x98;
    pub const UCMDARG3: usize = 0x9C;

    // IS bit definitions
    pub const IS_UTRCS: u32 = 1 << 0;   // Transfer Request Completion
    pub const IS_UPMS: u32 = 1 << 4;    // UIC Power Mode Status
    pub const IS_UHXS: u32 = 1 << 5;    // UIC Hibernate Exit Status
    pub const IS_UHES: u32 = 1 << 6;    // UIC Hibernate Enter Status
    pub const IS_UCCS: u32 = 1 << 10;   // UIC Command Completion

    // HCS bit definitions
    pub const HCS_DP: u32 = 1 << 0;     // Device Present
    pub const HCS_UTRLRDY: u32 = 1 << 1; // Transfer List Ready
    pub const HCS_UTMRLRDY: u32 = 1 << 2; // Task Mgmt List Ready
    pub const HCS_UCRDY: u32 = 1 << 3;  // UIC Command Ready
    pub const HCS_READY_MASK: u32 = 0xF; // All four ready bits
}

/// UPIU Transaction Codes
#[allow(dead_code)]
pub mod upiu {
    pub const NOP_OUT: u8 = 0x00;
    pub const COMMAND: u8 = 0x01;
    pub const QUERY_REQ: u8 = 0x16;
    pub const NOP_IN: u8 = 0x20;
    pub const RESPONSE: u8 = 0x21;
    pub const QUERY_RSP: u8 = 0x36;

    // Command flags
    pub const FLAG_READ: u8 = 0x40;
    pub const FLAG_WRITE: u8 = 0x20;

    // Query function
    pub const QUERY_FN_READ: u8 = 0x01;

    // Query opcodes
    pub const QUERY_OP_READ_DESC: u8 = 0x01;

    // Descriptor IDNs
    pub const DESC_DEVICE: u8 = 0x00;
    pub const DESC_UNIT: u8 = 0x02;
    pub const DESC_GEOMETRY: u8 = 0x07;
    pub const DESC_STRING: u8 = 0x05;
}

/// SCSI opcodes
mod scsi {
    pub const READ_10: u8 = 0x28;
    pub const WRITE_10: u8 = 0x2A;
    pub const SYNCHRONIZE_CACHE_10: u8 = 0x35;
    pub const MODE_SENSE_10: u8 = 0x5A;
#[allow(dead_code)] pub const TEST_UNIT_READY: u8 = 0x00;
}

/// Overall Command Status values (UTRD DW2)
#[allow(dead_code)]
mod ocs {
    pub const SUCCESS: u8 = 0x00;
    pub const INVALID_CMD_TABLE: u8 = 0x01;
    pub const INVALID_PRDT: u8 = 0x02;
    pub const MISMATCH_DATA_BUF: u8 = 0x03;
    pub const MISMATCH_RESP: u8 = 0x04;
    pub const PEER_COMM_FAIL: u8 = 0x05;
    pub const ABORTED: u8 = 0x06;
    pub const FATAL_ERROR: u8 = 0x07;
    pub const INVALID: u8 = 0x0F;  // Not yet completed
}

/// Exynos vendor-specified HCI register offsets (from `ufs_cal::base::HCI` = G#1320_1100). Subset used by `full_init`; full map in the reference `ufs-vs-regs.h`.
#[allow(dead_code)]
mod vs {
    pub const TXPRDT_ENTRY_SIZE: usize = 0x00;
    pub const RXPRDT_ENTRY_SIZE: usize = 0x04;
    pub const US_TO_CNT_VAL: usize = 0x0C;
    pub const UTRL_NEXUS_TYPE: usize = 0x40;
    pub const UTMRL_NEXUS_TYPE: usize = 0x44;
    pub const SW_RST: usize = 0x50;
    pub const DATA_REORDER: usize = 0x60;
    pub const AXIDMA_RWDATA_BURST_LEN: usize = 0x6C;
    pub const GPIO_OUT: usize = 0x70;         // bit 0 = UFS device reset_n line
    pub const ERROR_EN_DL_LAYER: usize = 0x7C;
    pub const ERROR_EN_N_LAYER: usize = 0x80;
    pub const ERROR_EN_T_LAYER: usize = 0x84;
    pub const V2P1_CTRL: usize = 0x8C;        // bit 16 = IA_TICK_SEL
    pub const CLKSTOP_CTRL: usize = 0xB0;     // forced clock stops
    pub const FORCE_HCS: usize = 0xB4;        // AUTO clock-stop enables — the M-PHY APB hang gate
    pub const IOP_ACG_DISABLE: usize = 0x100;

    pub const SW_RST_MASK: u32 = 0b11;        // UNIPRO | LINK
    pub const PRDT_PREFETCH_EN: u32 = 1 << 31;
    pub const WLU_EN: u32 = 1 << 31;
    /// All auto clock-stop enable bits (CLK_STOP_CTRL_EN_ALL + core clk). We keep them OFF for the whole session: we poll, power is irrelevant during bring-up, and the auto-gate is what bus-hung the AP on every past PMA/vendor access.
    pub const FORCE_HCS_ALL_EN: u32 = 0xFF0;
    pub const CLK_STOP_ALL: u32 = 0x1F;
}

/// UNIPRO register offsets (from `ufs_cal::base::UNIPRO`) read by `full_init`.
mod unip {
    pub const PA_AVAILRXDATALANES: usize = 0x3100;
    pub const PA_CONNECTEDRXDATALANES: usize = 0x3204;
    pub const PA_ACTIVERXDATALANES: usize = 0x3200;
    pub const PA_DBG_OPTION_SUITE_1: usize = 0x39A8;
    pub const PA_DBG_OPTION_SUITE_2: usize = 0x39B4;
    // gs-kernel runtime values — the proven Linux re-link path (which, like us, re-links from a fresh HCE reset rather than reusing ABL's link). Toggling these to ABL's captured values (G#98913C1C/G#E01C195F) made no difference to link startup, so match the reference.
    pub const DBG_SUITE1_ENABLE: u32 = 0x90913C1C;
    pub const DBG_SUITE2_ENABLE: u32 = 0xE01C115F;
}

/// UIC command opcodes.
mod uic {
    pub const DME_GET: u32 = 0x01;
    pub const DME_SET: u32 = 0x02;
    pub const DME_LINKSTARTUP: u32 = 0x16;
    pub const DME_HIBERN8_ENTER: u32 = 0x17;
    pub const DME_HIBERN8_EXIT: u32 = 0x18;
}

/// UniPro PA-layer MIB attribute IDs for the power-mode change.
mod pa {
    pub const ACTIVETXDATALANES: u32 = 0x1560;
    pub const TXGEAR: u32 = 0x1568;
    pub const TXTERMINATION: u32 = 0x1569;
    pub const HSSERIES: u32 = 0x156A;
    pub const PWRMODE: u32 = 0x1571;
    pub const ACTIVERXDATALANES: u32 = 0x1580;
    pub const RXGEAR: u32 = 0x1583;
    pub const RXTERMINATION: u32 = 0x1584;
}

/// UTP Transfer Request Descriptor (32 bytes, in DRAM).
#[repr(C, align(32))]
struct Utrd {
    dw: [u32; 8],
}

/// UTP Command Descriptor — Command UPIU + Response UPIU + PRDT. Must be 128-byte aligned. Fixed layout: [0x000..0x200) Command UPIU (512 bytes) [0x200..0x400) Response UPIU (512 bytes) [0x400..0x8400) the PRDT: room for RUN_MAX entries at the 128-byte stride the controller takes when the inline-encryption descriptor type is set (`PRDT_STRIDE`), which holds them at the standard 16 too.
#[repr(C, align(128))]
struct Ucd {
    cmd_upiu: [u8; 512],
    rsp_upiu: [u8; 512],
    prdt: [PrdtEntry; PRDT_SLOTS],
}

/// The most blocks one command moves (`read_run_lun`, `write_run_lun`): 1 MiB, the kernel's run buffer, a PRDT entry of 4 KiB each (Linux's ufs-exynos holds every segment to 4096 bytes, `max_segment_size`, and its block layer sends up to 1 MiB a command: the shape this controller already takes from Android). 128 KiB until 2026-11-11, when a 24 MB value's 6,200 blocks went in some 370 commands at 175 MB/s, each command's own latency paid at queue depth one (owner, 2026-11-11: "2.9s for a 24MB read is embarassing").
pub const RUN_MAX: usize = 1 << 8;
/// PRDT slots of 16 bytes: RUN_MAX entries at the larger stride (128 bytes, eight slots each).
const PRDT_SLOTS: usize = RUN_MAX << 3;

/// The controller's PRDT entry stride, learned once (`probe_prdt_stride`): 0 not yet known, 16 the standard entry, 128 the inline-encryption entry (FMPSECURITY0.DESCTYPE 3, set through EL3 by Linux's pixel-ufs-crypto: a jump from Android leaves it so; ABL's cold path is not known to), 1 multi-entry commands refused (the probe failed: runs go a block a command, as before). A single-entry command reads its one entry at offset 0 either way, which is why the block-at-a-time path never had to know.
pub static PRDT_STRIDE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Every command's time split (2026-11-11, measuring the vault's 24 MB read before fixing it), in counter ticks: [0] the cache upkeep around it (the descriptors' and the data's clean before the doorbell and clean-and-invalidate after: ferros runs UFS non-coherent, kernel cold_ufs.rs, so the upkeep is per line of every byte moved), [1] the doorbell to completion (the link and the device). Read by the kernel's `diag "ufs runs"`, zeroed by its reset.
pub static CMD_TICKS: [core::sync::atomic::AtomicU64; 2] = [const { core::sync::atomic::AtomicU64::new(0) }; 2];
/// Runs off by hand (`diag "ufs runs off"`): every run a block a command, to measure the difference on the same boot.
/// How a persistent write reaches the medium past the device's own write cache (the owner, 2026-11-22: a cache flush per commit, the true on-disk guarantee): 0 SYNCHRONIZE CACHE at each `sync_cache_lun` (the default), 1 FUA on every write and `sync_cache_lun` a no-op, 2 neither (as before 2026-11-22; development, to measure what the guarantee costs). `diag "ufs durable sync|fua|off"`.
pub static DURABLE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// SYNCHRONIZE CACHE commands sent and their ticks, for `diag "ufs durable"`.
pub static SYNC_STATS: [core::sync::atomic::AtomicU64; 2] = [const { core::sync::atomic::AtomicU64::new(0) }; 2];

/// WRITE(10)'s byte 1 under `DURABLE`: FUA (bit 3) in mode 1, else none.
fn write_flags() -> u8 {
    if DURABLE.load(core::sync::atomic::Ordering::Relaxed) == 1 { 0x08 } else { 0 }
}

pub static RUNS_ON: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

/// Physical Region Description Table entry (16 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
struct PrdtEntry {
    base_addr_lo: u32,
    base_addr_hi: u32,
    reserved: u32,
    size: u32, // byte count - 1
}

/// Static DMA buffers for UFS transfers. Single slot — we do one command at a time.
#[repr(C, align(1024))]
struct UfsBuffers {
    utrd: Utrd,
    _pad: [u8; 992], // pad to 1024 for UTRD list alignment
    ucd: Ucd,
    data: [u8; 4096], // one block data buffer
}

/// UTP Task Management Request List — 1 slot (80-byte UTMRD). Never ringed; exists so HCS.UTMRLRDY has a valid base and the run-stop bit can be set, matching the standard `make_hba_operational` flow.
#[repr(C, align(1024))]
struct UtmrlBuf {
    utmrd: [u32; 32],
}

#[unsafe(link_section = ".bss.dma.ufs")] // device DMA: kept uncached by the kernel's cache map; its own pages so the HSI2 S2MPU can allow UFS exactly these
static mut UTMRL_BUF: UtmrlBuf = UtmrlBuf { utmrd: [0; 32] };

#[unsafe(link_section = ".bss.dma.ufs")] // device DMA: kept uncached by the kernel's cache map; its own pages so the HSI2 S2MPU can allow UFS exactly these
static mut UFS_BUF: UfsBuffers = UfsBuffers {
    utrd: Utrd { dw: [0; 8] },
    _pad: [0; 992],
    ucd: Ucd {
        cmd_upiu: [0; 512],
        rsp_upiu: [0; 512],
        prdt: [PrdtEntry {
            base_addr_lo: 0,
            base_addr_hi: 0,
            reserved: 0,
            size: 0,
        }; PRDT_SLOTS],
    },
    data: [0; 4096],
};

/// The most commands `run_queued` keeps in flight (transfer slots 1 to QUEUE_MOST; the controller has 32, CAP's NUTRS).
pub const QUEUE_MOST: usize = 1 << 3;

/// `run_queued`'s command descriptors, one a slot (slot 0 keeps UFS_BUF's): development, docs/RAW-VIDEO.md.
#[unsafe(link_section = ".bss.dma.ufs")] // device DMA: kept uncached by the kernel's cache map; its own pages so the HSI2 S2MPU can allow UFS exactly these
static mut QUEUE: [Ucd; QUEUE_MOST] = [const { Ucd { cmd_upiu: [0; 512], rsp_upiu: [0; 512], prdt: [PrdtEntry { base_addr_lo: 0, base_addr_hi: 0, reserved: 0, size: 0 }; PRDT_SLOTS] } }; QUEUE_MOST];

/// Probe result from UFS controller.
#[derive(Default)]
pub struct UfsProbe {
    pub hce: u32,
    pub hcs: u32,
    pub cap: u32,
    pub ver: u32,
    pub link_up: bool,
    pub nop_ok: bool,
    pub nop_ocs: u8,
    pub nop_rsp: u8,
    pub nop_rsp_raw: [u8; 4], // first 4 bytes of response UPIU
    /// Raw descriptor bytes for debugging
    pub geo_raw: [u8; 32],
    pub unit0_raw: [u8; 32],
    pub geo_len: usize,
    pub unit0_len: usize,
    /// Geometry descriptor fields
    pub geo_ok: bool,
    pub total_raw_capacity_sectors: u64,  // in 512-byte units
    pub segment_size: u32,                // in 512-byte units
    pub min_block_size_exp: u8,           // block = 2^exp * 512
    pub num_lun: u8,
    /// Unit 0 descriptor fields
    pub unit0_ok: bool,
    pub unit0_block_size_exp: u8,         // block = 2^exp * 512
    pub unit0_block_count: u64,
    pub unit0_erase_block_size: u32,      // in allocation units
}

/// A SCSI READ(10) or WRITE(10) of `n` blocks at `lba`.
fn rw10(op: u8, lba: u32, n: u16) -> [u8; 10] {
    [op, 0, (lba >> 24) as u8, (lba >> 16) as u8, (lba >> 8) as u8, lba as u8, 0, (n >> 8) as u8, n as u8, 0]
}

/// A PRDT entry for one 4 KiB block at `addr`, written `off` bytes into the table at `p`.
unsafe fn prdt_at(p: *mut u8, off: usize, addr: usize) {
    let a = addr as u64;
    unsafe { core::ptr::write(p.add(off) as *mut PrdtEntry, PrdtEntry { base_addr_lo: a as u32, base_addr_hi: (a >> 32) as u32, reserved: 0, size: 4095 }) };
}

pub struct UfsController {
    base: usize,
}

/// UTP transfers that never completed (the time-bounded completion wait below gave up): a link that is up but has lost a command. Read by the kernel's DIAG.
pub static UFS_LOST: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The link hibernates when idle (POWER.md, 2026-10-25), as Linux's clock gating does on this host (zuma's device tree has no auto-hibernate, so Linux enters by hand): `h8_enter_if_idle` after an idle stretch — DME_HIBERN8_ENTER, IS.UHES, the post-enter PHY cal, the internal clocks stopped — and every command first brings the link back (`h8_wake`: clocks on, the pre-exit PHY cal, DME_HIBERN8_EXIT, IS.UHXS). On by default (`H8_ENABLED`; `diag ufs h8 off` holds the link awake): only the service loop ever enters it, after the boot. Measured 2026-10-25: screen off 1.69 → 1.04 W, screen on 2.2 → 1.61 W — the link had idled at full speed for as long as ferros ran. Counts for DIAG: entries, exits, failures (an enter or exit that did not complete; the link is then treated as awake and the next command shows whether it lives).
/// Where a write may land (`WRITE_RULE`): 0 anywhere, the rule of a board whose partitions the kernel's write paths were written for; 1 nowhere; 2 only inside `WRITE_WINDOW` on LU 0.
/// Under 1 and 2 every query that writes (an attribute, a flag set or cleared) is refused too. A refused command is not sent and answers as aborted; the link's own bring-up (`full_init`, its fDeviceInit flag) is no write to what the device keeps and is not refused.
/// For a board whose flash holds something that is not ferros's (komodo, 2026-12-16: its Android, beside a ferros partition): nothing outside the window can be changed by a path written for another board's layout.
pub static WRITE_RULE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// The window of rule 2: the first and the last block of LU 0 a write may touch.
pub static WRITE_WINDOW: [core::sync::atomic::AtomicU64; 2] = [const { core::sync::atomic::AtomicU64::new(0) }; 2];
/// One block outside the window that rule 2 lets be written too: bit 63 set, the LU in bits 32 to 39, the block in the low 32. Zero is none.
/// komodo's is the slot record in devinfo (LU 3, block 6): its bootloader takes a try from the booted slot at every start until that slot is marked successful, and with none left it stops in fastboot (komodo, 2026-12-16, six starts after the seed went into slot b).
pub static WRITE_BLOCK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Whether `n` blocks at `lba` of `lun` may be written under `WRITE_RULE`.
fn may_write(lun: u8, lba: u32, n: usize) -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    match WRITE_RULE.load(Relaxed) {
        0 => true,
        2 => (lun == 0 && n > 0 && lba as u64 >= WRITE_WINDOW[0].load(Relaxed) && lba as u64 + n as u64 - 1 <= WRITE_WINDOW[1].load(Relaxed)) || (n == 1 && WRITE_BLOCK.load(Relaxed) == 1 << 63 | (lun as u64) << 32 | lba as u64),
        _ => false,
    }
}

pub static H8_ENABLED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);
static H8_ON: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static H8_LAST_USE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static H8_COUNTS: [core::sync::atomic::AtomicU32; 3] = [core::sync::atomic::AtomicU32::new(0), core::sync::atomic::AtomicU32::new(0), core::sync::atomic::AtomicU32::new(0)];
/// The clocks the hibernate stops: Linux's CLK_STOP_ALL (REFCLKOUT, REFCLK, UNIPRO MCLK and PCLK, G#17) — not `vs::CLK_STOP_ALL` (G#1F), which also stops the M-PHY's APB clock; Linux leaves that one running.
const H8_CLK_STOP: u32 = 0x17;
const H8_CAL: crate::ufs_cal::CalParams = crate::ufs_cal::CalParams { available_lane: 2, connected_rx_lane: 2, active_rx_lane: 2 };

#[cfg(target_arch = "aarch64")]
fn ticks() -> u64 {
    let t: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) t) };
    t
}
#[cfg(target_arch = "aarch64")]
fn tick_hz() -> u64 {
    let f: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) f) };
    f
}
#[cfg(not(target_arch = "aarch64"))]
fn ticks() -> u64 { 0 }
#[cfg(not(target_arch = "aarch64"))]
fn tick_hz() -> u64 { 1 }

impl UfsController {
    /// Wait for the transfer request to complete (IS.UTRCS), at most `ms`; a command that never completes is counted in `UFS_LOST` and left to the caller's OCS check. Bounded by time, not by a count of register reads: the count-bounded polls took seconds each with no watchdog pet, and a reloaded kernel whose re-initialised link lost a command read as a hung kernel (2026-10-23).
    fn wait_transfer(&self, ms: u64) -> bool {
        let t0 = ticks();
        let limit = tick_hz() / 1000 * ms;
        loop {
            let is = self.read_reg(regs::IS);
            if is & regs::IS_UTRCS != 0 {
                self.write_reg(regs::IS, regs::IS_UTRCS);
                return true;
            }
            if ticks().wrapping_sub(t0) > limit {
                UFS_LOST.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                return false;
            }
        }
    }
}

impl UfsController {
    pub fn new(base: usize) -> Self {
        Self { base }
    }

    /// Resume from ABL's initialized state at the default QCM6490 base. ABL leaves HCE=1 and link up. We just set up our transfer list.
    pub fn resume() -> Self {
        let ctrl = Self::new(ferros_layout::UFS_BASE);
        ctrl.init_transfer_list();
        ctrl
    }

    fn read_reg(&self, offset: usize) -> u32 {
        crate::ufs_cal::trace_read32(self.base + offset)
    }

    fn write_reg(&self, offset: usize, val: u32) {
        crate::ufs_cal::trace_write32(self.base + offset, val)
    }

    /// Check if the controller is enabled and the link is up.
    pub fn link_is_up(&self) -> bool {
        let hce = self.read_reg(regs::HCE);
        let hcs = self.read_reg(regs::HCS);
        (hce & 1) != 0 && (hcs & regs::HCS_READY_MASK) == regs::HCS_READY_MASK
    }

    /// Set up our own transfer request list and start it.
    /// Stops the list first: UTRLBA is only sampled while UTRLRSR=0, so rebasing a running list (e.g. a RUN payload attaching with its own UFS_BUF after the kernel already started one) is silently ignored and every command then completes into the OLD descriptor — the payload sees its UTRD stuck at OCS=G#F.
    pub fn init_transfer_list(&self) {
        unsafe {
            let utrd_addr = &raw const UFS_BUF.utrd as usize as u64;
            self.write_reg(regs::UTRLRSR, 0);
            self.write_reg(regs::UTRLBA, utrd_addr as u32);
            self.write_reg(regs::UTRLBAU, (utrd_addr >> 32) as u32);
            // Clear any pending interrupts
            self.write_reg(regs::IS, 0xFFFF_FFFF);
            // Start the transfer request list
            self.write_reg(regs::UTRLRSR, 1);
        }
    }

    /// The controller's standard words a kernel reads before it adopts a link another image left up (kernel/src/cold_ufs.rs `adopt_seed`): reads only, nothing written.
    /// In order: HCE, HCS, IS, IE, UTRLBA, UTRLBAU, UTRLDBR, UTRLRSR, UTMRLBA, UTMRLBAU, UTMRLDBR, UTMRLRSR.
    pub fn list_state(&self) -> [u32; 12] {
        [regs::HCE, regs::HCS, regs::IS, regs::IE, regs::UTRLBA, regs::UTRLBAU, regs::UTRLDBR, regs::UTRLRSR, regs::UTMRLBA, regs::UTMRLBAU, regs::UTMRLDBR, regs::UTMRLRSR].map(|r| self.read_reg(r))
    }

    /// Where this image's own request lists lie: (the transfer list, the task management list), the values `adopt_lists` and `full_init` write to UTRLBA and UTMRLBA.
    pub fn own_lists(&self) -> (u64, u64) {
        unsafe { (&raw const UFS_BUF.utrd as usize as u64, &raw const UTMRL_BUF as usize as u64) }
    }

    /// Both request lists moved to this image's own memory on a live link, with no host reset: each list stopped (run-stop 0), its base written, pending interrupt status cleared, each list started again.
    /// UFSHCI lets a base be written only while its list's run-stop bit is 0 (`init_transfer_list` has the measurement: a base written under a running list is ignored), and a list may be stopped only with nothing in its doorbell, which is the caller's to have read first (`list_state`).
    /// The transfer list's move is `init_transfer_list`'s, run on the device at every reload; the task management list's move on a live link is new here (`full_init` writes that base once, after a host reset) and NOT RUN ON A DEVICE.
    /// Returns what the controller holds after it, for the caller to hold against `own_lists`: [UTRLRSR read after the stop, UTMRLRSR read after the stop, UTRLBA, UTRLBAU, UTMRLBA, UTMRLBAU, UTRLRSR, UTMRLRSR, HCS], the last seven read after the start.
    pub fn adopt_lists(&self) -> [u32; 9] {
        let (utrl, utmrl) = self.own_lists();
        self.write_reg(regs::UTRLRSR, 0);
        self.write_reg(regs::UTMRLRSR, 0);
        let stopped = [self.read_reg(regs::UTRLRSR), self.read_reg(regs::UTMRLRSR)];
        self.write_reg(regs::UTRLBA, utrl as u32);
        self.write_reg(regs::UTRLBAU, (utrl >> 32) as u32);
        self.write_reg(regs::UTMRLBA, utmrl as u32);
        self.write_reg(regs::UTMRLBAU, (utmrl >> 32) as u32);
        self.write_reg(regs::IS, 0xFFFF_FFFF);
        self.write_reg(regs::UTMRLRSR, 1);
        self.write_reg(regs::UTRLRSR, 1);
        [stopped[0], stopped[1], self.read_reg(regs::UTRLBA), self.read_reg(regs::UTRLBAU), self.read_reg(regs::UTMRLBA), self.read_reg(regs::UTMRLBAU), self.read_reg(regs::UTRLRSR), self.read_reg(regs::UTMRLRSR), self.read_reg(regs::HCS)]
    }

    /// One NOP OUT on the link as it stands, waited `ms` at most: (OCS, the response's transaction code); OCS G#F is no completion in that time.
    /// `live_nop` with the caller's own deadline, for a caller that must give up before the watchdog does (kernel/src/cold_ufs.rs `adopt_seed`).
    pub fn nop_within(&self, ms: u64) -> (u8, u8) {
        let (ocs, rsp, _) = self.send_nop_within(ms);
        (ocs, rsp)
    }

    /// Build and send a NOP OUT to verify device responsiveness, waited one second at most.
    fn send_nop(&self) -> (u8, u8, [u8; 4]) {
        self.send_nop_within(1000)
    }

    /// `send_nop` with the completion's wait named.
    fn send_nop_within(&self, ms: u64) -> (u8, u8, [u8; 4]) {
        unsafe {
            let buf = &raw mut UFS_BUF;

            // Zero out UCD
            core::ptr::write_bytes(&raw mut (*buf).ucd as *mut u8, 0, core::mem::size_of::<Ucd>());

            // NOP OUT UPIU: transaction_code = 0x00, rest zero
            (*buf).ucd.cmd_upiu[0] = upiu::NOP_OUT;
            (*buf).ucd.cmd_upiu[3] = 0; // task tag 0

            // Build UTRD
            let ucd_addr = &raw const (*buf).ucd as usize as u64;
            (*buf).utrd.dw[0] = 0;
            // DW0 byte 3: interrupt=1, direction=0, cmd_type=1 (native UFS)
            (*buf).utrd.dw[0] = (1 << 24) // interrupt
                | (0 << 25)               // no data direction
                | (1 << 28);              // command_type = native UFS
            (*buf).utrd.dw[1] = 0;
            (*buf).utrd.dw[2] = 0x0F00_0000; // OCS = INVALID (byte 8 in LE = DW2 bits [7:0])
            // Actually OCS is at byte offset 8 of the UTRD = DW2. On LE: DW2 byte 0 (lowest) = OCS. So 0x0F in bits [7:0].
            (*buf).utrd.dw[2] = 0x0000_000F; // OCS = INVALID
            (*buf).utrd.dw[3] = 0;
            (*buf).utrd.dw[4] = ucd_addr as u32;
            (*buf).utrd.dw[5] = (ucd_addr >> 32) as u32;
            // Response UPIU: offset=0x80 DWORDs (0x200 bytes), length=0x80 DWORDs
            (*buf).utrd.dw[6] = (0x0080 << 16) | 0x0080;
            // PRDT: offset=0x100 DWORDs (0x400 bytes), length=0 entries
            (*buf).utrd.dw[7] = (0x0100 << 16) | 0x0000;

            // Cache clean
            let utrd_addr_phys = &raw const (*buf).utrd as usize;
            let ucd_addr_phys = &raw const (*buf).ucd as usize;
            crate::mmio::cache_clean(utrd_addr_phys, 32);
            crate::mmio::cache_clean(ucd_addr_phys, 1024);
            core::arch::asm!("dsb sy");

            // Ring doorbell (slot 0), the link awake first.
            self.ring_management_within(ms);

            // Read results
            crate::mmio::cache_invalidate(utrd_addr_phys, 32);
            crate::mmio::cache_invalidate(ucd_addr_phys, 1024);
            let ocs = ((*buf).utrd.dw[2] & 0xFF) as u8;
            let rsp_code = (*buf).ucd.rsp_upiu[0]; // transaction code
            let mut rsp_raw = [0u8; 4];
            rsp_raw.copy_from_slice(&(&(*buf).ucd.rsp_upiu)[..4]);
            (ocs, rsp_code, rsp_raw)
        }
    }

    /// Send a Query Request to read a descriptor. Returns the descriptor bytes (up to 255) or empty on failure.
    /// Read a descriptor (QUERY READ DESCRIPTOR): (bytes, length, OCS).
    pub fn read_descriptor(&self, idn: u8, index: u8) -> ([u8; 256], usize, u8) {
        self.query_read_descriptor(idn, index)
    }

    fn query_read_descriptor(&self, idn: u8, index: u8) -> ([u8; 256], usize, u8) {
        let mut desc = [0u8; 256];
        unsafe {
            let buf = &raw mut UFS_BUF;

            // Zero UCD
            core::ptr::write_bytes(&raw mut (*buf).ucd as *mut u8, 0, core::mem::size_of::<Ucd>());

            // Query Request UPIU
            (*buf).ucd.cmd_upiu[0] = upiu::QUERY_REQ;
            (*buf).ucd.cmd_upiu[1] = 0; // flags
            (*buf).ucd.cmd_upiu[3] = 0; // task tag — MUST match the doorbell slot (we always ring slot 0)
            (*buf).ucd.cmd_upiu[5] = upiu::QUERY_FN_READ; // query function
            // Data segment length (big-endian u16 at bytes 10-11)
            (*buf).ucd.cmd_upiu[10] = 0;
            (*buf).ucd.cmd_upiu[11] = 0xFF; // max 255 bytes

            // TSF (Transaction Specific Fields) at bytes 12-31
            (*buf).ucd.cmd_upiu[12] = upiu::QUERY_OP_READ_DESC; // opcode
            (*buf).ucd.cmd_upiu[13] = idn;     // descriptor IDN
            (*buf).ucd.cmd_upiu[14] = index;    // index
            (*buf).ucd.cmd_upiu[15] = 0;        // selector
            // Length at bytes 18-19 (big-endian)
            (*buf).ucd.cmd_upiu[18] = 0;
            (*buf).ucd.cmd_upiu[19] = 0xFF;

            // Build UTRD
            let ucd_addr = &raw const (*buf).ucd as usize as u64;
            (*buf).utrd.dw[0] = (1 << 24)  // interrupt
                | (0 << 25)                 // no data direction (descriptor comes in response UPIU)
                | (1 << 28);               // command_type = native UFS (device mgmt)
            (*buf).utrd.dw[1] = 0;
            (*buf).utrd.dw[2] = 0x0000_000F; // OCS = INVALID
            (*buf).utrd.dw[3] = 0;
            (*buf).utrd.dw[4] = ucd_addr as u32;
            (*buf).utrd.dw[5] = (ucd_addr >> 32) as u32;
            (*buf).utrd.dw[6] = (0x0080 << 16) | 0x0080;
            (*buf).utrd.dw[7] = (0x0100 << 16) | 0x0000;

            // Cache clean + doorbell
            let utrd_phys = &raw const (*buf).utrd as usize;
            let ucd_phys = &raw const (*buf).ucd as usize;
            crate::mmio::cache_clean(utrd_phys, 32);
            crate::mmio::cache_clean(ucd_phys, 1024);
            core::arch::asm!("dsb sy");

            self.ring_management();

            // Read results
            crate::mmio::cache_invalidate(utrd_phys, 32);
            crate::mmio::cache_invalidate(ucd_phys, 1024);
            let ocs = ((*buf).utrd.dw[2] & 0xFF) as u8;

            if ocs == ocs::SUCCESS {
                // Response UPIU: descriptor data starts at byte 32
                let rsp_data_len = (((*buf).ucd.rsp_upiu[10] as usize) << 8)
                    | ((*buf).ucd.rsp_upiu[11] as usize);
                let copy_len = rsp_data_len.min(256);
                desc[..copy_len].copy_from_slice(&(&(*buf).ucd.rsp_upiu)[32..32 + copy_len]);
                (desc, copy_len, ocs)
            } else {
                (desc, 0, ocs)
            }
        }
    }

    /// A Query Request with no data segment (READ ATTRIBUTE, READ FLAG): the response UPIU's transaction-specific fields (bytes 12..32) and the OCS.
    fn query_tsf(&self, opcode: u8, idn: u8, index: u8) -> ([u8; 20], u8) {
        self.query_tsf_fn(upiu::QUERY_FN_READ, opcode, idn, index)
    }

    fn query_tsf_fn(&self, function: u8, opcode: u8, idn: u8, index: u8) -> ([u8; 20], u8) {
        self.query_tsf_fn_value(function, opcode, idn, index, 0)
    }

    /// The query with a VALUE field (TSF bytes 8..12, big-endian): WRITE ATTRIBUTE carries the new value there; every other query ignores it.
    fn query_tsf_fn_value(&self, function: u8, opcode: u8, idn: u8, index: u8, value: u32) -> ([u8; 20], u8) {
        // Function G#81 is the standard write request: refused wherever writes are ruled (`WRITE_RULE`).
        if function == 0x81 && WRITE_RULE.load(core::sync::atomic::Ordering::Relaxed) != 0 {
            return ([0u8; 20], ocs::ABORTED);
        }
        let mut tsf = [0u8; 20];
        unsafe {
            let buf = &raw mut UFS_BUF;
            core::ptr::write_bytes(&raw mut (*buf).ucd as *mut u8, 0, core::mem::size_of::<Ucd>());
            (*buf).ucd.cmd_upiu[0] = upiu::QUERY_REQ;
            (*buf).ucd.cmd_upiu[3] = 0;
            (*buf).ucd.cmd_upiu[5] = function;
            (*buf).ucd.cmd_upiu[12] = opcode;
            (*buf).ucd.cmd_upiu[13] = idn;
            (*buf).ucd.cmd_upiu[14] = index;
            (*buf).ucd.cmd_upiu[15] = 0;
            for (k, b) in value.to_be_bytes().iter().enumerate() {
                (*buf).ucd.cmd_upiu[20 + k] = *b;
            }
            let ucd_addr = &raw const (*buf).ucd as usize as u64;
            (*buf).utrd.dw[0] = (1 << 24) | (1 << 28);
            (*buf).utrd.dw[1] = 0;
            (*buf).utrd.dw[2] = 0x0000_000F;
            (*buf).utrd.dw[3] = 0;
            (*buf).utrd.dw[4] = ucd_addr as u32;
            (*buf).utrd.dw[5] = (ucd_addr >> 32) as u32;
            (*buf).utrd.dw[6] = (0x0080 << 16) | 0x0080;
            (*buf).utrd.dw[7] = (0x0100 << 16) | 0x0000;
            let utrd_phys = &raw const (*buf).utrd as usize;
            let ucd_phys = &raw const (*buf).ucd as usize;
            crate::mmio::cache_clean(utrd_phys, 32);
            crate::mmio::cache_clean(ucd_phys, 1024);
            core::arch::asm!("dsb sy");
            self.ring_management();
            crate::mmio::cache_invalidate(utrd_phys, 32);
            crate::mmio::cache_invalidate(ucd_phys, 1024);
            let ocs = ((*buf).utrd.dw[2] & 0xFF) as u8;
            tsf.copy_from_slice(&(&(*buf).ucd.rsp_upiu)[12..32]);
            (tsf, ocs)
        }
    }

    /// QUERY READ ATTRIBUTE: the attribute's value (big-endian in the response's VALUE field), or None on a failed query / query-response error.
    pub fn read_attribute(&self, idn: u8, index: u8) -> Option<u32> {
        let (tsf, ocs) = self.query_tsf(0x03, idn, index);
        // Response TSF: byte 3 (UPIU byte 15) carries the query response code; 0 = success.
        if ocs != ocs::SUCCESS || tsf[3] != 0 {
            return None;
        }
        Some(u32::from_be_bytes([tsf[8], tsf[9], tsf[10], tsf[11]]))
    }

    /// QUERY WRITE ATTRIBUTE (write function): true when the device accepted it. `bBootLunEn` (G#00) is the one that matters: 1 = boot from Boot LU A, 2 = Boot LU B; the ROM reads it to pick the bootloader chain, and the bootloader boots the Android slot of the same letter (its "boot slot" is decided before it reads devinfo). Persistent. Never write 0 (boot disabled).
    pub fn write_attribute(&self, idn: u8, index: u8, value: u32) -> bool {
        let (tsf, ocs) = self.query_tsf_fn_value(0x81, 0x04, idn, index, value);
        ocs == ocs::SUCCESS && tsf[3] == 0
    }

    /// QUERY SET FLAG (write function): true when the device accepted it. `fPowerOnWPEn` (G#03) makes every power-on-protected LU read-only until the next reset.
    pub fn set_flag(&self, idn: u8) -> bool {
        let (tsf, ocs) = self.query_tsf_fn(0x81, 0x06, idn, 0);
        ocs == ocs::SUCCESS && tsf[3] == 0
    }

    /// QUERY CLEAR FLAG (write function): true when the device accepted it.
    pub fn clear_flag(&self, idn: u8) -> bool {
        let (tsf, ocs) = self.query_tsf_fn(0x81, 0x07, idn, 0);
        ocs == ocs::SUCCESS && tsf[3] == 0
    }

    /// QUERY READ FLAG: the flag's value (the low byte of the VALUE field), or None.
    pub fn read_flag(&self, idn: u8) -> Option<bool> {
        let (tsf, ocs) = self.query_tsf(0x05, idn, 0);
        if ocs != ocs::SUCCESS || tsf[3] != 0 {
            return None;
        }
        Some(tsf[11] & 1 == 1)
    }

    /// The controller's capabilities word (UFSHCI CAP at +0, read only; bit 28 CRYPTO, the standard inline crypto support), as `probe` reads it.
    pub fn capabilities(&self) -> u32 {
        self.read_reg(regs::CAP)
    }

    /// Probe the UFS controller and device.
    pub fn probe(&self) -> UfsProbe {
        let mut p = UfsProbe::default();

        p.hce = self.read_reg(regs::HCE);
        p.hcs = self.read_reg(regs::HCS);
        p.cap = self.read_reg(regs::CAP);
        p.ver = self.read_reg(regs::VER);
        p.link_up = self.link_is_up();

        if !p.link_up {
            return p;
        }

        // Set up our transfer list
        self.init_transfer_list();

        // NOP OUT to verify device
        let (nop_ocs, nop_rsp, nop_raw) = self.send_nop();
        p.nop_ocs = nop_ocs;
        p.nop_rsp = nop_rsp;
        p.nop_rsp_raw = nop_raw;
        p.nop_ok = nop_ocs == ocs::SUCCESS && nop_rsp == upiu::NOP_IN;

        if !p.nop_ok {
            return p;
        }

        // Read Geometry Descriptor (IDN 0x07)
        let (geo, geo_len, geo_ocs) = self.query_read_descriptor(upiu::DESC_GEOMETRY, 0);
        p.geo_len = geo_len;
        p.geo_raw[..32.min(geo_len)].copy_from_slice(&geo[..32.min(geo_len)]);
        if geo_ocs == ocs::SUCCESS && geo_len >= 0x20 {
            p.geo_ok = true;
            // qTotalRawDeviceCapacity at offset 0x04, 8 bytes big-endian
            p.total_raw_capacity_sectors =
                ((geo[0x04] as u64) << 56) | ((geo[0x05] as u64) << 48)
                | ((geo[0x06] as u64) << 40) | ((geo[0x07] as u64) << 32)
                | ((geo[0x08] as u64) << 24) | ((geo[0x09] as u64) << 16)
                | ((geo[0x0A] as u64) << 8) | (geo[0x0B] as u64);
            // dSegmentSize at offset 0x0D, 4 bytes big-endian
            p.segment_size =
                ((geo[0x0D] as u32) << 24) | ((geo[0x0E] as u32) << 16)
                | ((geo[0x0F] as u32) << 8) | (geo[0x10] as u32);
            p.min_block_size_exp = geo[0x12];
            p.num_lun = geo[0x0C];
        }

        // Read Unit Descriptor for LUN 0 (IDN 0x02, index 0)
        let (unit, unit_len, unit_ocs) = self.query_read_descriptor(upiu::DESC_UNIT, 0);
        p.unit0_len = unit_len;
        p.unit0_raw[..32.min(unit_len)].copy_from_slice(&unit[..32.min(unit_len)]);
        if unit_ocs == ocs::SUCCESS && unit_len >= 0x20 {
            p.unit0_ok = true;
            p.unit0_block_size_exp = unit[0x0A];
            // qLogicalBlockCount at offset 0x0B, 8 bytes big-endian
            p.unit0_block_count =
                ((unit[0x0B] as u64) << 56) | ((unit[0x0C] as u64) << 48)
                | ((unit[0x0D] as u64) << 40) | ((unit[0x0E] as u64) << 32)
                | ((unit[0x0F] as u64) << 24) | ((unit[0x10] as u64) << 16)
                | ((unit[0x11] as u64) << 8) | (unit[0x12] as u64);
            // dEraseBlockSize at offset 0x13, 4 bytes big-endian
            p.unit0_erase_block_size =
                ((unit[0x13] as u32) << 24) | ((unit[0x14] as u32) << 16)
                | ((unit[0x15] as u32) << 8) | (unit[0x16] as u32);
        }

        p
    }

    /// Common UTRD setup, doorbell, poll, return OCS. Caller must have already filled ucd.cmd_upiu and prdt.
    /// Wait up to `ms` for an IS bit, and clear it: true if it came.
    fn wait_is(&self, bit: u32, ms: u64) -> bool {
        let end = ticks() + tick_hz() / 1000 * ms;
        while ticks() < end {
            if self.read_reg(regs::IS) & bit != 0 {
                self.write_reg(regs::IS, bit);
                return true;
            }
        }
        false
    }

    /// Out of hibernate before a command (Exynos hibern8_notify EXIT: clocks on, then the pre-exit cal, then the DME command).
    fn h8_wake(&self) {
        use core::sync::atomic::Ordering::Relaxed;
        if !H8_ON.load(Relaxed) {
            return;
        }
        self.hci_w(vs::CLKSTOP_CTRL, self.hci(vs::CLKSTOP_CTRL) & !H8_CLK_STOP);
        crate::ufs_cal::pre_h8_exit(H8_CAL);
        let ok = matches!(self.uic_cmd(uic::DME_HIBERN8_EXIT, 0, 0, 0), Ok(0)) && self.wait_is(regs::IS_UHXS, 20);
        H8_ON.store(false, Relaxed);
        H8_COUNTS[if ok { 1 } else { 2 }].fetch_add(1, Relaxed);
    }

    /// The link awake now, whatever its state: before a reload hands the controller to a kernel that expects it awake.
    pub fn h8_wake_now(&self) {
        self.h8_wake();
    }

    /// When the link last carried a command, while it is awake and hibernate is on: a sleeping caller wakes for `h8_enter_if_idle` at that plus its idle time (ferros_kernel service loop, the dark idle). None when hibernated or switched off.
    pub fn h8_awake_since() -> Option<u64> {
        use core::sync::atomic::Ordering::Relaxed;
        (H8_ENABLED.load(Relaxed) && !H8_ON.load(Relaxed)).then(|| H8_LAST_USE.load(Relaxed))
    }

    /// Into hibernate if the link has been idle `idle_ticks` with nothing in the doorbell (Exynos hibern8_notify ENTER: the DME command, then the post-enter cal, then the clocks stopped). Returns whether it went in. Callers hold the kernel lock, as every command does.
    pub fn h8_enter_if_idle(&self, idle_ticks: u64) -> bool {
        use core::sync::atomic::Ordering::Relaxed;
        if !H8_ENABLED.load(Relaxed) || H8_ON.load(Relaxed) || ticks().wrapping_sub(H8_LAST_USE.load(Relaxed)) < idle_ticks || !self.link_is_up() || self.read_reg(regs::UTRLDBR) != 0 {
            return false;
        }
        let ok = matches!(self.uic_cmd(uic::DME_HIBERN8_ENTER, 0, 0, 0), Ok(0)) && self.wait_is(regs::IS_UHES, 20);
        if !ok {
            H8_COUNTS[2].fetch_add(1, Relaxed);
            H8_LAST_USE.store(ticks(), Relaxed);
            return false;
        }
        crate::ufs_cal::post_h8_enter(H8_CAL);
        self.hci_w(vs::CLKSTOP_CTRL, self.hci(vs::CLKSTOP_CTRL) | H8_CLK_STOP);
        H8_ON.store(true, Relaxed);
        H8_COUNTS[0].fetch_add(1, Relaxed);
        true
    }

    /// Ring slot 0 for a device-management UPIU (NOP OUT, QUERY) and wait for it, the link brought out of hibernate first as for every command. The queries rang the doorbell on a hibernated link (clocks stopped) whenever nothing had touched the flash for 16 ms: the command never completed, came back OCS G#F, and stayed in the doorbell (`diag ufsdesc` empty, 2026-11-07).
    fn ring_management(&self) {
        self.ring_management_within(1000)
    }

    /// `ring_management` with the completion's wait named.
    fn ring_management_within(&self, ms: u64) {
        self.h8_wake();
        self.nexus(false); // device-management UPIU: nexus bit clear
        self.write_reg(regs::UTRLDBR, 1);
        let _ = self.wait_transfer(ms);
        H8_LAST_USE.store(ticks(), core::sync::atomic::Ordering::Relaxed);
    }

    fn send_command(&self, cmd_type: u32, direction: u32, prdt_count: u16) -> u8 {
        let data = unsafe { &raw const UFS_BUF.data as usize };
        self.send_command_on(cmd_type, direction, prdt_count, 16 * prdt_count as usize, (data, 4096))
    }

    /// `send_command` with the PRDT's bytes in use and the data's range (address, length) named: what the caches are cleaned and invalidated over.
    fn send_command_on(&self, cmd_type: u32, direction: u32, prdt_count: u16, prdt_bytes: usize, data: (usize, usize)) -> u8 {
        self.h8_wake();
        let r = self.send_command_awake(cmd_type, direction, prdt_count, prdt_bytes, data);
        H8_LAST_USE.store(ticks(), core::sync::atomic::Ordering::Relaxed);
        r
    }

    fn send_command_awake(&self, cmd_type: u32, direction: u32, prdt_count: u16, prdt_bytes: usize, data: (usize, usize)) -> u8 {
        unsafe {
            let buf = &raw mut UFS_BUF;
            let ucd_addr = &raw const (*buf).ucd as usize as u64;

            // Build UTRD
            (*buf).utrd.dw[0] = (1 << 24)          // interrupt
                | (direction << 25)                  // data direction
                | (cmd_type << 28);                  // command type
            (*buf).utrd.dw[1] = 0;
            (*buf).utrd.dw[2] = 0x0000_000F;        // OCS = INVALID
            (*buf).utrd.dw[3] = 0;
            (*buf).utrd.dw[4] = ucd_addr as u32;
            (*buf).utrd.dw[5] = (ucd_addr >> 32) as u32;
            (*buf).utrd.dw[6] = (0x0080 << 16) | 0x0080; // response: offset=0x80 DW, len=0x80 DW
            (*buf).utrd.dw[7] = (0x0100 << 16) | (prdt_count as u32); // prdt: offset=0x100 DW

            // Cache clean UTRD + UCD (its two UPIUs and the PRDT in use) + the data
            let t0 = ticks();
            let utrd_phys = &raw const (*buf).utrd as usize;
            let ucd_phys = &raw const (*buf).ucd as usize;
            let ucd_len = 1024 + prdt_bytes;
            crate::mmio::cache_clean(utrd_phys, 32);
            crate::mmio::cache_clean(ucd_phys, ucd_len);
            crate::mmio::cache_clean(data.0, data.1);
            core::arch::asm!("dsb sy");

            // Ring doorbell
            let t1 = ticks();
            self.nexus(cmd_type == 0); // SCSI (cmd_type 0) sets the nexus bit, native UFS (query) clears it
            self.write_reg(regs::UTRLDBR, 1);

            // Completion, time-bounded (wait_transfer).
            let _ = self.wait_transfer(4000);

            // Invalidate caches to see DMA results
            let t2 = ticks();
            crate::mmio::cache_invalidate(utrd_phys, 32);
            crate::mmio::cache_invalidate(ucd_phys, ucd_len);
            crate::mmio::cache_invalidate(data.0, data.1);
            use core::sync::atomic::Ordering::Relaxed;
            CMD_TICKS[0].fetch_add(t1 - t0 + ticks() - t2, Relaxed);
            CMD_TICKS[1].fetch_add(t2 - t1, Relaxed);

            ((*buf).utrd.dw[2] & 0xFF) as u8
        }
    }

    /// Build a SCSI Command UPIU in the UCD.
    fn build_scsi_upiu(&self, lun: u8, tag: u8, flags: u8, xfer_len: u32, cdb: &[u8]) {
        unsafe {
            let buf = &raw mut UFS_BUF;
            // Zero command UPIU
            core::ptr::write_bytes((&raw mut (*buf).ucd.cmd_upiu) as *mut u8, 0, 512);

            (*buf).ucd.cmd_upiu[0] = upiu::COMMAND;   // transaction code
            (*buf).ucd.cmd_upiu[1] = flags;            // R/W flags
            (*buf).ucd.cmd_upiu[2] = lun;              // LUN
            (*buf).ucd.cmd_upiu[3] = tag;              // task tag
            (*buf).ucd.cmd_upiu[4] = 0;                // command set type = SCSI

            // Expected data transfer length (big-endian u32, bytes 12-15)
            (*buf).ucd.cmd_upiu[12] = (xfer_len >> 24) as u8;
            (*buf).ucd.cmd_upiu[13] = (xfer_len >> 16) as u8;
            (*buf).ucd.cmd_upiu[14] = (xfer_len >> 8) as u8;
            (*buf).ucd.cmd_upiu[15] = xfer_len as u8;

            // CDB at bytes 16-31 (zero-padded)
            let copy_len = cdb.len().min(16);
            for i in 0..copy_len {
                (*buf).ucd.cmd_upiu[16 + i] = cdb[i];
            }

            // Zero response UPIU
            core::ptr::write_bytes((&raw mut (*buf).ucd.rsp_upiu) as *mut u8, 0, 512);
        }
    }

    /// Set up PRDT entry 0 pointing to the data buffer.
    fn setup_prdt(&self, byte_count: u32) {
        unsafe {
            let buf = &raw mut UFS_BUF;
            let data_addr = &raw const (*buf).data as usize as u64;
            (*buf).ucd.prdt[0].base_addr_lo = data_addr as u32;
            (*buf).ucd.prdt[0].base_addr_hi = (data_addr >> 32) as u32;
            (*buf).ucd.prdt[0].reserved = 0;
            (*buf).ucd.prdt[0].size = byte_count - 1; // byte count minus 1
        }
    }

    /// Read one 4KB block from UFS LUN 0. Returns OCS (0 = success). Data is in the internal buffer.
    pub fn read_block(&self, lba: u32) -> u8 {
        self.read_block_lun(0, lba)
    }

    /// Read one 4KB block from the given UFS LUN (husky: LUN 0 = sda, the main disk; LUN 3 = sdd, devinfo). Returns OCS (0 = success). Data is in the internal buffer.
    pub fn read_block_lun(&self, lun: u8, lba: u32) -> u8 {
        // SCSI READ(10) CDB: opcode=0x28, LBA (big-endian), transfer length=1 block
        let cdb = [
            scsi::READ_10,
            0x00,                        // flags
            (lba >> 24) as u8,           // LBA [31:24]
            (lba >> 16) as u8,           // LBA [23:16]
            (lba >> 8) as u8,            // LBA [15:8]
            lba as u8,                   // LBA [7:0]
            0x00,                        // group
            0x00, 0x01,                  // transfer length = 1 block
            0x00,                        // control
        ];

        self.build_scsi_upiu(lun, 0, upiu::FLAG_READ, 4096, &cdb);
        self.setup_prdt(4096);

        // direction=2 (device→host), cmd_type=0 (SCSI), 1 PRDT entry
        self.send_command(0, 2, 1)
    }

    /// Write one 4KB block to UFS LUN 0. Caller must fill data buffer first via `data_buffer_mut()`. Returns OCS (0 = success).
    pub fn write_block(&self, lba: u32) -> u8 {
        self.write_block_lun(0, lba)
    }

    /// Write one 4KB block to the given UFS LUN. Caller must fill data buffer first via `data_buffer_mut()`. Returns OCS (0 = success).
    pub fn write_block_lun(&self, lun: u8, lba: u32) -> u8 {
        if !may_write(lun, lba, 1) {
            return ocs::ABORTED;
        }
        // SCSI WRITE(10) CDB
        let cdb = [
            scsi::WRITE_10,
            write_flags(),               // FUA under DURABLE 1
            (lba >> 24) as u8,
            (lba >> 16) as u8,
            (lba >> 8) as u8,
            lba as u8,
            0x00,
            0x00, 0x01,                  // transfer length = 1 block
            0x00,
        ];

        self.build_scsi_upiu(lun, 0, upiu::FLAG_WRITE, 4096, &cdb);
        self.setup_prdt(4096);

        // direction=1 (host→device), cmd_type=0 (SCSI), 1 PRDT entry
        self.send_command(0, 1, 1)
    }

    /// Everything `lun` holds in its volatile write cache written to the medium (SYNCHRONIZE CACHE(10), LBA 0 and no count: the whole unit), under `DURABLE` 0; a no-op under 1 (every write was FUA) and 2. Whether it completed with OCS 0 and SCSI status 0. The completion wait is the HAL's (4 s), a flush of a full cache being far below it.
    pub fn sync_cache_lun(&self, lun: u8) -> bool {
        use core::sync::atomic::Ordering::Relaxed;
        if DURABLE.load(Relaxed) != 0 {
            return true;
        }
        let t = ticks();
        let cdb = [scsi::SYNCHRONIZE_CACHE_10, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        self.build_scsi_upiu(lun, 0, 0, 0, &cdb);
        // No data: no PRDT entry, direction none.
        let ok = self.send_command(0, 0, 0) == 0 && self.last_response_status() == 0;
        SYNC_STATS[0].fetch_add(1, Relaxed);
        SYNC_STATS[1].fetch_add(ticks() - t, Relaxed);
        ok
    }

    /// The caching mode page's write cache bits of `lun` (MODE SENSE(10), page G#08, current values): Some((WCE, RCD)), WCE 1 a volatile write cache on, RCD 1 the read cache off; None when the command failed.
    pub fn caching_page(&self, lun: u8) -> Option<(bool, bool)> {
        // DBD (byte 1 bit 3): no block descriptors, so the page follows the 8-byte header; 32 bytes take the header and the page's first bytes.
        let cdb = [scsi::MODE_SENSE_10, 0x08, 0x08, 0, 0, 0, 0, 0, 32, 0];
        self.build_scsi_upiu(lun, 0, upiu::FLAG_READ, 32, &cdb);
        self.setup_prdt(32);
        if self.send_command(0, 2, 1) != 0 || self.last_response_status() != 0 {
            return None;
        }
        let d = self.data_buffer();
        // The page: byte 0 its code (G#08, the PS bit masked), byte 2 WCE (bit 2) and RCD (bit 0).
        if d[8] & 0x3F != 0x08 {
            return None;
        }
        Some((d[10] & 4 != 0, d[10] & 1 != 0))
    }

    /// `n` consecutive blocks (1 to RUN_MAX) of `lun` from `lba` into `dst`, n × 4 KiB of device-DMA memory (the UFS's own pages, which its S2MPU lets it reach), identity-mapped: one READ(10) of n blocks once the PRDT stride is known (`PRDT_STRIDE`), else a block a command through the one-block buffer. Whether every command completed with OCS 0 and SCSI status 0.
    pub fn read_run_lun(&self, lun: u8, lba: u32, n: usize, dst: usize) -> bool {
        self.run(lun, lba, n, dst, false)
    }

    /// `read_run_lun`'s other half: `n` blocks from `src` written at `lba`.
    pub fn write_run_lun(&self, lun: u8, lba: u32, n: usize, src: usize) -> bool {
        self.run(lun, lba, n, src, true)
    }

    fn run(&self, lun: u8, lba: u32, n: usize, buf: usize, write: bool) -> bool {
        use core::sync::atomic::Ordering::Relaxed;
        if write && !may_write(lun, lba, n) {
            return false;
        }
        let stride = PRDT_STRIDE.load(Relaxed) as usize;
        if n > 1 && RUNS_ON.load(Relaxed) && (stride == 16 || stride == 128) {
            let mut cdb = rw10(if write { scsi::WRITE_10 } else { scsi::READ_10 }, lba, n as u16);
            if write {
                cdb[1] = write_flags();
            }
            self.build_scsi_upiu(lun, 0, if write { upiu::FLAG_WRITE } else { upiu::FLAG_READ }, (n << 12) as u32, &cdb);
            unsafe {
                let p = &raw mut UFS_BUF.ucd.prdt as *mut u8;
                // Every byte of the entries in use zero first: at the larger stride an entry's inline-encryption fields (des3's crypto bit, the IV, the nonce) stay off.
                core::ptr::write_bytes(p, 0, n * stride);
                for i in 0..n {
                    prdt_at(p, i * stride, buf + (i << 12));
                }
            }
            return self.send_command_on(0, if write { 1 } else { 2 }, n as u16, n * stride, (buf, n << 12)) == 0 && self.last_response_status() == 0;
        }
        for k in 0..n {
            let at = buf + (k << 12);
            let ocs = if write {
                unsafe { core::ptr::copy_nonoverlapping(at as *const u8, (&raw mut UFS_BUF.data) as *mut u8, 4096) };
                self.write_block_lun(lun, lba + k as u32)
            } else {
                self.read_block_lun(lun, lba + k as u32)
            };
            if ocs != 0 || self.last_response_status() != 0 {
                return false;
            }
            if !write {
                unsafe { core::ptr::copy_nonoverlapping((&raw const UFS_BUF.data) as *const u8, at as *mut u8, 4096) };
            }
        }
        true
    }

    /// Development (docs/RAW-VIDEO.md, 2026-11-19): the flash's rate at a queue deeper than one.
    /// `cmds` commands of `n` blocks (1 to RUN_MAX) at consecutive places from `lba` of `lun`, up to `depth` (1 to QUEUE_MOST) in flight at once in transfer slots 1 to `depth`, every command's data the same `n` blocks at `buf` (device DMA memory, identity-mapped).
    /// A measure, not a store: every write carries the same bytes and every read lands on the same bytes, so the data is the bounce's whatever it held.
    /// Returns (commands completed with OCS 0 and SCSI status 0, the ticks from the first doorbell to the last completion).
    /// The PRDT's stride must be known (`PRDT_STRIDE` 16 or 128); 0 commands otherwise.
    pub fn run_queued(&self, lun: u8, lba: u32, n: usize, cmds: usize, depth: usize, buf: usize, write: bool) -> (usize, u64) {
        use core::sync::atomic::Ordering::Relaxed;
        if write && !may_write(lun, lba, n * cmds) {
            return (0, 0);
        }
        let stride = PRDT_STRIDE.load(Relaxed) as usize;
        if !(stride == 16 || stride == 128) {
            return (0, 0);
        }
        self.h8_wake();
        unsafe {
            let list = &raw mut UFS_BUF.utrd as *mut u32;
            let q = &raw mut QUEUE;
            // Each slot's command descriptor: a READ(10) or WRITE(10) UPIU, its tag the slot, the PRDT the n blocks at buf.
            let fill = |s: usize, at: u32| {
                let u = &raw mut (*q)[s - 1];
                core::ptr::write_bytes(u as *mut u8, 0, 1024);
                let c = &raw mut (*u).cmd_upiu as *mut u8;
                let cdb = rw10(if write { scsi::WRITE_10 } else { scsi::READ_10 }, at, n as u16);
                let len = (n << 12) as u32;
                for (k, b) in [upiu::COMMAND, if write { upiu::FLAG_WRITE } else { upiu::FLAG_READ }, lun, s as u8, 0].iter().enumerate() {
                    c.add(k).write(*b);
                }
                for (k, b) in len.to_be_bytes().iter().enumerate() {
                    c.add(12 + k).write(*b);
                }
                for (k, b) in cdb.iter().enumerate() {
                    c.add(16 + k).write(*b);
                }
                let p = &raw mut (*u).prdt as *mut u8;
                core::ptr::write_bytes(p, 0, n * stride);
                for i in 0..n {
                    prdt_at(p, i * stride, buf + (i << 12));
                }
                let ucd = u as usize as u64;
                let d = list.add(s * 8);
                d.write_volatile((1 << 24) | ((if write { 1 } else { 2 }) << 25));
                d.add(1).write_volatile(0);
                d.add(2).write_volatile(0xF);
                d.add(3).write_volatile(0);
                d.add(4).write_volatile(ucd as u32);
                d.add(5).write_volatile((ucd >> 32) as u32);
                d.add(6).write_volatile((0x0080 << 16) | 0x0080);
                d.add(7).write_volatile((0x0100 << 16) | n as u32);
                crate::mmio::cache_clean(u as usize, 1024 + n * stride);
                crate::mmio::cache_clean(d as usize, 32);
            };
            crate::mmio::cache_clean(buf, n << 12);
            core::arch::asm!("dsb sy");
            let nexus_before = self.hci(vs::UTRL_NEXUS_TYPE);
            let mask = ((1u32 << depth) - 1) << 1;
            self.hci_w(vs::UTRL_NEXUS_TYPE, nexus_before | mask);
            let (mut issued, mut done, mut ok) = (0usize, 0usize, 0usize);
            let t0 = ticks();
            let mut last = t0;
            // Slot s's place while it is in flight, to check its answer.
            let mut busy = 0u32;
            while done < cmds {
                // Every free slot given the next command, one doorbell write for all of them.
                let mut ring = 0u32;
                for s in 1..=depth {
                    if issued < cmds && busy & 1 << s == 0 {
                        fill(s, lba + (issued * n) as u32);
                        busy |= 1 << s;
                        ring |= 1 << s;
                        issued += 1;
                    }
                }
                if ring != 0 {
                    core::arch::asm!("dsb sy");
                    self.write_reg(regs::UTRLDBR, ring);
                }
                // Wait for any slot of ours to finish (its doorbell bit cleared), at most a second.
                let since = ticks();
                let mut fin;
                loop {
                    fin = busy & !self.read_reg(regs::UTRLDBR);
                    if fin != 0 || ticks().wrapping_sub(since) > tick_hz() {
                        break;
                    }
                }
                if fin == 0 {
                    UFS_LOST.fetch_add(1, Relaxed);
                    break;
                }
                last = ticks();
                for s in 1..=depth {
                    if fin & 1 << s != 0 {
                        let d = list.add(s * 8);
                        crate::mmio::cache_invalidate(d as usize, 32);
                        let u = &raw const (*q)[s - 1];
                        crate::mmio::cache_invalidate(&raw const (*u).rsp_upiu as usize, 512);
                        ok += (d.add(2).read_volatile() & 0xFF == 0 && (*u).rsp_upiu[7] == 0) as usize;
                        done += 1;
                    }
                }
                busy &= !fin;
            }
            self.write_reg(regs::IS, regs::IS_UTRCS);
            self.hci_w(vs::UTRL_NEXUS_TYPE, nexus_before);
            if !write {
                crate::mmio::cache_invalidate(buf, n << 12);
            }
            H8_LAST_USE.store(ticks(), Relaxed);
            (ok, last - t0)
        }
    }

    /// Reads at a queue deeper than one, each command its own place (2026-11-28, the vault process's index walks and furrow runs: a kist's 49 MB capsule read in 526 ms, most of it some two thousand single-block commands one at a time).
    /// `runs` are READ(10) commands of `lun`, each (lba, n) with n from 1 to RUN_MAX blocks and every n together at most RUN_MAX; run k lands right after run k - 1 in `buf` (device DMA memory, identity-mapped), up to `depth` (1 to QUEUE_MOST) commands in flight at once in transfer slots 1 to `depth`.
    /// Whether every command completed with OCS 0 and SCSI status 0.
    /// A command of more than one block needs the PRDT's stride (`PRDT_STRIDE` 16 or 128) and runs on (`RUNS_ON`); without them every command goes as `read_run_lun` sends it, one after another.
    pub fn read_list_lun(&self, lun: u8, runs: &[(u32, usize)], depth: usize, buf: usize) -> bool {
        use core::sync::atomic::Ordering::Relaxed;
        let stride = PRDT_STRIDE.load(Relaxed) as usize;
        let multi = runs.iter().any(|r| r.1 > 1);
        if multi && !(RUNS_ON.load(Relaxed) && (stride == 16 || stride == 128)) {
            let mut at = buf;
            for &(lba, n) in runs {
                if !self.run(lun, lba, n, at, false) {
                    return false;
                }
                at += n << 12;
            }
            return true;
        }
        // A single-entry command's one entry lies at offset 0 under either stride (`PRDT_STRIDE`), so single blocks go queued before the stride is known.
        let stride = if stride == 16 || stride == 128 { stride } else { 16 };
        let total: usize = runs.iter().map(|r| r.1).sum();
        self.h8_wake();
        let t0 = ticks();
        unsafe {
            let list = &raw mut UFS_BUF.utrd as *mut u32;
            let q = &raw mut QUEUE;
            // Slot s's command descriptor: a READ(10) UPIU of run k, its tag the slot, the PRDT the run's blocks at their place in buf.
            let fill = |s: usize, lba: u32, n: usize, at: usize| {
                let u = &raw mut (*q)[s - 1];
                core::ptr::write_bytes(u as *mut u8, 0, 1024);
                let c = &raw mut (*u).cmd_upiu as *mut u8;
                let cdb = rw10(scsi::READ_10, lba, n as u16);
                for (k, b) in [upiu::COMMAND, upiu::FLAG_READ, lun, s as u8, 0].iter().enumerate() {
                    c.add(k).write(*b);
                }
                for (k, b) in ((n << 12) as u32).to_be_bytes().iter().enumerate() {
                    c.add(12 + k).write(*b);
                }
                for (k, b) in cdb.iter().enumerate() {
                    c.add(16 + k).write(*b);
                }
                let p = &raw mut (*u).prdt as *mut u8;
                core::ptr::write_bytes(p, 0, n * stride);
                for i in 0..n {
                    prdt_at(p, i * stride, at + (i << 12));
                }
                let ucd = u as usize as u64;
                let d = list.add(s * 8);
                d.write_volatile((1 << 24) | (2 << 25));
                d.add(1).write_volatile(0);
                d.add(2).write_volatile(0xF);
                d.add(3).write_volatile(0);
                d.add(4).write_volatile(ucd as u32);
                d.add(5).write_volatile((ucd >> 32) as u32);
                d.add(6).write_volatile((0x0080 << 16) | 0x0080);
                d.add(7).write_volatile((0x0100 << 16) | n as u32);
                crate::mmio::cache_clean(u as usize, 1024 + n * stride);
                crate::mmio::cache_clean(d as usize, 32);
            };
            crate::mmio::cache_clean(buf, total << 12);
            core::arch::asm!("dsb sy");
            let nexus_before = self.hci(vs::UTRL_NEXUS_TYPE);
            let mask = ((1u32 << depth) - 1) << 1;
            self.hci_w(vs::UTRL_NEXUS_TYPE, nexus_before | mask);
            let t1 = ticks();
            let (mut issued, mut done, mut ok, mut at) = (0usize, 0usize, 0usize, buf);
            let mut busy = 0u32;
            while done < runs.len() {
                // Every free slot given the next command, one doorbell write for all of them.
                let mut ring = 0u32;
                for s in 1..=depth {
                    if issued < runs.len() && busy & 1 << s == 0 {
                        let (lba, n) = runs[issued];
                        fill(s, lba, n, at);
                        at += n << 12;
                        busy |= 1 << s;
                        ring |= 1 << s;
                        issued += 1;
                    }
                }
                if ring != 0 {
                    core::arch::asm!("dsb sy");
                    self.write_reg(regs::UTRLDBR, ring);
                }
                // Any slot of ours finished (its doorbell bit cleared), at most a second.
                let since = ticks();
                let mut fin;
                loop {
                    fin = busy & !self.read_reg(regs::UTRLDBR);
                    if fin != 0 || ticks().wrapping_sub(since) > tick_hz() {
                        break;
                    }
                }
                if fin == 0 {
                    UFS_LOST.fetch_add(1, Relaxed);
                    break;
                }
                for s in 1..=depth {
                    if fin & 1 << s != 0 {
                        let d = list.add(s * 8);
                        crate::mmio::cache_invalidate(d as usize, 32);
                        let u = &raw const (*q)[s - 1];
                        crate::mmio::cache_invalidate(&raw const (*u).rsp_upiu as usize, 512);
                        ok += (d.add(2).read_volatile() & 0xFF == 0 && (*u).rsp_upiu[7] == 0) as usize;
                        done += 1;
                    }
                }
                busy &= !fin;
            }
            let t2 = ticks();
            self.write_reg(regs::IS, regs::IS_UTRCS);
            self.hci_w(vs::UTRL_NEXUS_TYPE, nexus_before);
            crate::mmio::cache_invalidate(buf, total << 12);
            H8_LAST_USE.store(ticks(), Relaxed);
            CMD_TICKS[0].fetch_add(t1 - t0 + ticks() - t2, Relaxed);
            CMD_TICKS[1].fetch_add(t2 - t1, Relaxed);
            ok == runs.len()
        }
    }

    /// Learn the PRDT entry stride (`PRDT_STRIDE`) from blocks `lba` and `lba + 1` of `lun`, with `scratch` as six blocks of device-DMA memory: the two blocks are read a command each for reference, then together by one READ(10) whose second entry is written both at the standard offset (16) and at the inline-encryption one (128), each to its own block of `scratch` filled with a pattern; whichever receives the second block is the stride. Under either reading of the table every entry the controller takes points into `scratch`. The second block equal to the pattern: nothing learned (0), the next run asks again; the run command failing or landing anywhere else: multi-entry commands refused (1). Returns the stride as it now stands.
    pub fn probe_prdt_stride(&self, lun: u8, lba: u32, scratch: usize) -> u32 {
        use core::sync::atomic::Ordering::Relaxed;
        const PATTERN: u8 = 0xA5;
        let blk = |k: usize| unsafe { core::slice::from_raw_parts_mut((scratch + (k << 12)) as *mut u8, 4096) };
        // The references, a block a command: blocks 3 and 4 of the scratch.
        for (k, l) in [(3usize, lba), (4, lba + 1)] {
            if self.read_block_lun(lun, l) != 0 || self.last_response_status() != 0 {
                return PRDT_STRIDE.load(Relaxed);
            }
            blk(k).copy_from_slice(self.data_buffer());
        }
        if blk(4).iter().all(|&b| b == PATTERN) {
            return PRDT_STRIDE.load(Relaxed);
        }
        for k in 0..3 {
            blk(k).fill(PATTERN);
        }
        let cdb = rw10(scsi::READ_10, lba, 2);
        self.build_scsi_upiu(lun, 0, upiu::FLAG_READ, 2 << 12, &cdb);
        unsafe {
            let p = &raw mut UFS_BUF.ucd.prdt as *mut u8;
            core::ptr::write_bytes(p, 0, 2 * 128);
            prdt_at(p, 0, scratch);
            prdt_at(p, 16, scratch + (1 << 12));
            prdt_at(p, 128, scratch + (2 << 12));
        }
        let ok = self.send_command_on(0, 2, 2, 2 * 128, (scratch, 3 << 12)) == 0 && self.last_response_status() == 0;
        let pattern = |k: usize| blk(k).iter().all(|&b| b == PATTERN);
        let stride = if !ok || blk(0) != blk(3) {
            1
        } else if blk(1) == blk(4) && pattern(2) {
            16
        } else if blk(2) == blk(4) && pattern(1) {
            128
        } else {
            1
        };
        PRDT_STRIDE.store(stride, Relaxed);
        stride
    }

    /// Get a reference to the data buffer (for reading results after read_block).
    pub fn data_buffer(&self) -> &[u8; 4096] {
        unsafe { &(*(&raw const UFS_BUF)).data }
    }

    /// Get a mutable reference to the data buffer (for filling before write_block).
    pub fn data_buffer_mut(&self) -> &mut [u8; 4096] {
        unsafe { &mut (*(&raw mut UFS_BUF)).data }
    }

    /// Get the SCSI response status from the last command.
    pub fn last_response_status(&self) -> u8 {
        unsafe { (*(&raw const UFS_BUF)).ucd.rsp_upiu[7] }
    }

    /// First 16 bytes of the last Response UPIU (transaction code, flags, LUN, tag, response, status, ...). All zero = the controller never wrote a response (it never DMA'd the descriptors — points upstream of the device, at DMA/SysMMU/controller, not the device itself).
    pub fn response_upiu_head(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        unsafe {
            let rsp = &(*(&raw const UFS_BUF)).ucd.rsp_upiu;
            out.copy_from_slice(&rsp[..16]);
        }
        out
    }

    /// Raw UTRD OCS field (dw[2] & 0xFF) from the last command — 0xF is our pre-armed "INVALID" sentinel; if it's still 0xF the controller never wrote the descriptor back.
    pub fn last_ocs(&self) -> u8 {
        unsafe { ((*(&raw const UFS_BUF)).utrd.dw[2] & 0xFF) as u8 }
    }

    /// Physical address of the UTRD (== the value written to UTRLBA). No MMU on husky, so the CPU-visible address IS the physical address the UFS DMA master must reach.
    pub fn utrd_phys(&self) -> u64 {
        unsafe { &raw const UFS_BUF.utrd as usize as u64 }
    }

    /// Run one NOP OUT on the CURRENT link state without touching HCE/PHY/config — the pristine-ABL-link transfer test. Returns (ocs, rsp_transaction_code).
    pub fn live_nop(&self) -> (u8, u8) {
        let (ocs, rsp, _) = self.send_nop();
        (ocs, rsp)
    }

    /// Exit UFS hibernate on the live link. ABL parks UFS in HIBERN8 before handoff (its last UIC command reads DME_HIBERN8_ENTER=G#17): HCS reads link-up/ready but the transfer manager sits idle (never fetches the descriptor, no error, no timeout) until DME_HIBERN8_EXIT. Hibernate-exit completion is signalled by IS.UHXS (bit 5), NOT IS.UPMS (bit 4, which is for power-MODE changes) — waiting on UPMS reports a false failure and can trip UPMCRS fatal. MUST be the first UFS operation on the pristine link, before any doorbell ring or IS clear perturbs the hibernating state. Returns [is_before, uiccmd_last, uic_result, uhxs_completed, hcs_after, is_after]. uhxs_completed 1 = the link actually left hibernate.
    pub fn live_hibern8_exit(&self) -> [u32; 6] {
        let mut out = [0u32; 6];
        out[0] = self.read_reg(regs::IS);          // IS as ABL left it (UCCS from its HIBERN8_ENTER)
        out[1] = self.read_reg(regs::UICCMD);       // last UIC command (G#17 = HIBERN8_ENTER confirms hibernate)
        // Exynos hibern8_notify EXIT/PRE_CHANGE: ungate the internal clock, then run the pre-h8-exit PMA cal, BEFORE the DME command — else the exit hits an untuned PHY and UPMCRS goes fatal.
        self.unlock_clocks();
        let _ = crate::ufs_cal::pre_h8_exit(crate::ufs_cal::CalParams {
            available_lane: 2,
            connected_rx_lane: 2,
            active_rx_lane: 2,
        });
        self.write_reg(regs::IS, 0xFFFF_FFFF);      // clear ABL's stale UCCS/UHES before issuing exit
        out[2] = match self.uic_cmd(uic::DME_HIBERN8_EXIT, 0, 0, 0) {
            Ok(code) => code,
            Err(()) => 0xFFFF_FFFF,
        };
        let mut ok = false;
        for _ in 0..1_000_000u32 {
            if self.read_reg(regs::IS) & regs::IS_UHXS != 0 {
                self.write_reg(regs::IS, regs::IS_UHXS);
                ok = true;
                break;
            }
        }
        out[3] = ok as u32;
        out[4] = self.read_reg(regs::HCS);
        out[5] = self.read_reg(regs::IS);
        out
    }

    /// Snapshot 12 PMA/PA/UNIPRO registers for a working-vs-failed link register-diff (the concrete next lead in UFS.md). Clears the FORCE_HCS auto clock-stop gates first — a PMA read with the gate on bus-hangs the AP. Order: PMA COMN 0x000/0x140/0x150/0x19C/0x1A0/0xC74, PMA TRSV lane0 0x9F0/0x9F4/0xA00, UNIPRO PA_CTRLSTATE 0x15C / PA_TX_STATE 0x160 / MAXRXHSGEAR 0x321C.
    /// Full-range PMA dump into a dedicated array, matching the debug kernel's FPMA capture: [0..128] = COMN 0x000-0x1FC, [128..256] = TRSV0 0x800-0x9FC, stepping 4. Gates the APB clock per Linux's pma_readl (9C0 window). Call at the same PWM-G1 point as the kernel (post-linkstartup).
    pub fn dump_pma_full(&self) {
        let saved = self.hci(vs::FORCE_HCS);
        self.hci_w(vs::FORCE_HCS, 0x9C0); // open the M-PHY APB window
        unsafe {
            for i in 0..128usize {
                crate::ufs_cal::PMA_FULL[i] =
                    crate::mmio::read32(crate::ufs_cal::base::PMA + i * 4);
            }
            for i in 0..256usize {
                crate::ufs_cal::PMA_FULL[128 + i] =
                    crate::mmio::read32(crate::ufs_cal::base::PMA + 0x800 + i * 4);
            }
        }
        self.hci_w(vs::FORCE_HCS, saved);
    }

    pub fn snapshot_pma(&self) -> [u32; 12] {
        self.hci_w(vs::FORCE_HCS, self.hci(vs::FORCE_HCS) & !vs::FORCE_HCS_ALL_EN);
        self.hci_w(vs::CLKSTOP_CTRL, self.hci(vs::CLKSTOP_CTRL) & !vs::CLK_STOP_ALL);
        let pma = |off: usize| unsafe { crate::mmio::read32(crate::ufs_cal::base::PMA + off) };
        let uni = |off: usize| unsafe { crate::mmio::read32(crate::ufs_cal::base::UNIPRO + off) };
        [
            pma(0x000), pma(0x140), pma(0x150), pma(0x19C),
            pma(0x1A0), pma(0xC74), pma(0x9F0), pma(0x9F4),
            pma(0xA00), uni(0x15C), uni(0x160), uni(0x321C),
        ]
    }
}

/// Step numbers for `InitReport::fail_step` (0 = no failure). Each is also the bit index set in `steps` on success.
pub mod step {
    pub const CLOCKS: u32 = 1;
    pub const HCE_OFF: u32 = 2;
    pub const SW_RST: u32 = 3;
    pub const CONFIG_HOST: u32 = 4;
    pub const DEV_RESET: u32 = 5;
    pub const HCE_ON: u32 = 6;
    pub const LANES: u32 = 7;
    pub const PRE_LINK: u32 = 8;
    pub const LINKSTARTUP: u32 = 9;
    pub const DEVICE_PRESENT: u32 = 10;
    pub const POST_LINK: u32 = 11;
    pub const LISTS: u32 = 12;
    pub const NOP: u32 = 13;
    pub const FDEVICEINIT: u32 = 14;
    pub const PMC_CAL: u32 = 15;
    pub const PMC: u32 = 16;
}

/// Everything `full_init` measured, for DIAG reporting. All fields are raw u32 so the kernel can dump them without formatting logic.
#[derive(Default)]
pub struct InitReport {
    /// Bit N set = step N completed (see `step`).
    pub steps: u32,
    /// First step that failed, 0 if the whole sequence succeeded. HS gear failure (PMC) leaves the link usable at PWM-G1 — check `steps` bit PMC.
    pub fail_step: u32,
    pub avail_rx: u32,
    pub conn_rx: u32,
    pub active_rx: u32,
    /// EmbCalWait timeouts: pre_link | post_link<<8 | pre_pmc<<16.
    pub cal_timeouts: u32,
    pub linkstartup_tries: u32,
    /// DME_LINKSTARTUP UCMDARG2 result of the last try (0 = success).
    pub linkstartup_res: u32,
    pub hcs_after_link: u32,
    pub nop_tries: u32,
    pub nop_ocs: u32,
    pub fdev_ocs: u32,
    pub fdev_polls: u32,
    /// Which DME_SET failed during PMC (1-based index) <<8 | its result code. 0 = all fine.
    pub pmc_set_fail: u32,
    /// HCS.UPMCRS after the power-mode change (1 = PWR_LOCAL = success).
    pub upmcrs: u32,
    pub hcs_final: u32,
    /// DME_LINKSTARTUP_CNF_RESULT (UNIPRO G#7854) from the last attempt.
    pub ls_cnf: u32,
    /// DME_INTR_ERROR_CODE (UNIPRO G#7B20) from the last attempt.
    pub dme_err: u32,
    /// DBG_PA_CTRLSTATE (UNIPRO G#15C) from the last attempt.
    pub pa_state: u32,
    /// UECPA after the last attempt (clear-on-read; cleared before each attempt).
    pub uecpa: u32,
    /// gph5 DAT (G#1306_0004) after the GPIO_OUT device-reset pulse — bit1 should track the reset_n line if the pad is muxed to UFS function and GPIO_OUT reaches it.
    pub gph5_dat: u32,
    /// DBG_PA_TX_STATE (UNIPRO G#160) after link startup.
    pub pa_tx_state: u32,
    /// UEC family after link startup: UECDL G#3C | UECN G#40<<8 wouldn't fit; packed as UECDL[7:0]|UECN[15:8]|UECT[23:16]|UECDME[31:24] low bytes.
    pub uec_pack: u32,
    /// Clock/refclk state captured right before DME_LINKSTARTUP (the device needs its reference clock to respond). HCI_CLKSTOP_CTRL G#B0 (bit4 REFCLKOUT_STOP must be 0 = refclk running to device).
    pub clkstop_ctrl: u32,
    /// HCI_FORCE_HCS G#B4 (auto clock-stop enables; all should be clear after unlock).
    pub force_hcs: u32,
    /// HCI_MPHY_REFCLK_SEL G#108 (bit0).
    pub mphy_refclk_sel: u32,
    /// CMU_HSI2 QCH_CON_UFS_EMBD (G#1300_30C4) — UFS aclk Q-channel gate.
    pub cmu_qch: u32,
    /// CMU_HSI2 UFS UNIPRO clock gate (G#1300_2110).
    pub cmu_unipro_gate: u32,
    /// PCS cal read-back after pre_link (AUX-window path): RX-lane G#2094 (expect G#F6) | G#20BC<<8 (expect G#79) | TX-lane G#22A4<<16 (expect G#02). If these DON'T match, the AUX-window PCS writes aren't landing = the bug.
    pub pcs_readback: u32,
    /// GPH5CON (G#1306_0000) as full_init found it — pins 0/1 nibbles are the ufs_refclk_out / ufs_rst_n pinmux. Function 2 = both nibbles G#2. If gph5-0 (bits[3:0]) is NOT 2, ABL de-routed REFCLKOUT and the device gets no reference clock (Linux re-routes via pinctrl; we didn't).
    pub gph5_con_before: u32,
    /// GPH5CON after full_init routes both pins to function 2.
    pub gph5_con_after: u32,
}

impl UfsController {
    fn hci(&self, off: usize) -> u32 {
        crate::ufs_cal::trace_read32(crate::ufs_cal::base::HCI + off)
    }
    fn hci_w(&self, off: usize, v: u32) {
        crate::ufs_cal::trace_write32(crate::ufs_cal::base::HCI + off, v)
    }

    /// Exynos per-command nexus (the vendor driver's setup_xfer_req): tag 0's bit in HCI_UTRL_NEXUS_TYPE must be SET for a SCSI command and CLEAR for NOP OUT / query (device-management) UPIUs, rung just before the doorbell. The all-ones value config_host leaves wedges the NOP (OCS stays G#F): seen on the adopted handoff link (2026-08-19) and on the first cold link that came up (2026-10-14).
    fn nexus(&self, scsi: bool) {
        let v = self.hci(vs::UTRL_NEXUS_TYPE);
        self.hci_w(vs::UTRL_NEXUS_TYPE, if scsi { v | 1 } else { v & !1 });
    }
    fn unipro(&self, off: usize) -> u32 {
        crate::ufs_cal::trace_read32(crate::ufs_cal::base::UNIPRO + off)
    }
    fn unipro_w(&self, off: usize, v: u32) {
        crate::ufs_cal::trace_write32(crate::ufs_cal::base::UNIPRO + off, v)
    }

    /// Set the M-PHY clock gating to match Linux's working bring-up exactly. A ferros-vs-Linux FWTRACE diff showed HCI_FORCE_HCS (G#B4) was the ONLY register ferros programmed differently across the whole init: ferros zeroed it (all auto clock-stop enables OFF), Linux holds it at G#9C0 during cal and at DME_LINKSTARTUP. Zeroing it left the M-PHY clocked differently than the device expects, so the peer stayed silent at link startup. G#9C0 keeps REFCLKOUT_STOP_EN | UFSP_DRCG_EN | REFCLK_STOP_EN | UNIPRO_PCLK_STOP_EN enabled (auto-gate only when idle — harmless during active bring-up) while clearing MPHY_APBCLK_STOP_EN (bit10) and UNIPRO_MCLK_STOP_EN (bit5) so PMA/mclk stay accessible — which is exactly why we cleared FORCE_HCS in the first place (a PMA access with bit10 set bus-hangs the AP). CLKSTOP_CTRL (forced stops) still fully cleared, as Linux's gate_clk(false) does.
    fn unlock_clocks(&self) {
        self.hci_w(vs::FORCE_HCS, 0x9C0);
        self.hci_w(vs::CLKSTOP_CTRL, self.hci(vs::CLKSTOP_CTRL) & !vs::CLK_STOP_ALL);
    }

    /// Issue a UIC command and wait for completion. Returns the UCMDARG2 result code (0 = success) or Err on timeout / UCRDY never ready.
    pub fn uic_cmd(&self, cmd: u32, arg1: u32, arg2: u32, arg3: u32) -> Result<u32, ()> {
        let mut ready = false;
        for _ in 0..1_000_000u32 {
            if self.read_reg(regs::HCS) & regs::HCS_UCRDY != 0 {
                ready = true;
                break;
            }
        }
        if !ready {
            return Err(());
        }
        // No IS pre-clear — Linux goes straight from the UCRDY check to the arg writes (pending bits were cleared once at probe). On completion, write back exactly the IS value read (Linux clears UCCS|ULSS=G#404 together after linkstartup).
        self.write_reg(regs::UCMDARG1, arg1);
        self.write_reg(regs::UCMDARG2, arg2);
        self.write_reg(regs::UCMDARG3, arg3);
        self.write_reg(regs::UICCMD, cmd & 0xFF);
        for _ in 0..1_000_000u32 {
            let isv = self.read_reg(regs::IS);
            if isv & regs::IS_UCCS != 0 {
                self.write_reg(regs::IS, isv);
                return Ok(self.read_reg(regs::UCMDARG2) & 0xFF);
            }
        }
        Err(())
    }

    /// DME_SET of a PA MIB attribute (selector = lane, 0 for link-global).
    pub fn dme_set(&self, attr: u32, selector: u32, val: u32) -> Result<(), u32> {
        match self.uic_cmd(uic::DME_SET, (attr << 16) | selector, 0, val) {
            Ok(0) => Ok(()),
            Ok(code) => Err(code),
            Err(()) => Err(0xFFFF_FFFF),
        }
    }

    /// DME_GET of a MIB attribute — returns UCMDARG3 (the value).
    pub fn dme_get(&self, attr: u32, selector: u32) -> Result<u32, u32> {
        match self.uic_cmd(uic::DME_GET, (attr << 16) | selector, 0, 0) {
            Ok(0) => Ok(self.read_reg(regs::UCMDARG3)),
            Ok(code) => Err(code),
            Err(()) => Err(0xFFFF_FFFF),
        }
    }

    /// Send a Query flag request (set / read). Returns (OCS, flag value from the response TSF).
    fn query_flag(&self, query_fn: u8, opcode: u8, idn: u8) -> (u8, u32) {
        unsafe {
            let buf = &raw mut UFS_BUF;
            core::ptr::write_bytes(&raw mut (*buf).ucd as *mut u8, 0, core::mem::size_of::<Ucd>());
            (*buf).ucd.cmd_upiu[0] = upiu::QUERY_REQ;
            (*buf).ucd.cmd_upiu[3] = 0; // task tag = doorbell slot
            (*buf).ucd.cmd_upiu[5] = query_fn;
            (*buf).ucd.cmd_upiu[12] = opcode;
            (*buf).ucd.cmd_upiu[13] = idn;
        }
        let ocs = self.send_command(1, 0, 0);
        let value = unsafe {
            let rsp = &(*(&raw const UFS_BUF)).ucd.rsp_upiu;
            ((rsp[20] as u32) << 24) | ((rsp[21] as u32) << 16) | ((rsp[22] as u32) << 8) | rsp[23] as u32
        };
        (ocs, value)
    }

    /// Full Exynos UFSHCI re-initialization from HCE reset, replaying what ABL's LK driver does: vendor config at enable time, M-PHY/UNIPRO cal, DME_LINKSTARTUP, device init, HS-G4 power mode.
    /// Leaves all UFS clocks forced on (FORCE_HCS = 0) — see `vs::FORCE_HCS_ALL_EN`.
    pub fn full_init(&self) -> InitReport {
        use crate::ufs_cal::{self, udelay};
        let mut r = InitReport::default();
        ufs_cal::trace_reset(); // record every MMIO write for a ferros-side FWTRACE vs Linux
        let mut done = |r: &mut InitReport, s: u32| r.steps |= 1 << s;
        macro_rules! fail {
            ($r:expr, $s:expr) => {{
                $r.fail_step = $s;
                return $r;
            }};
        }

        // FAITHFUL REPLAY of Linux's combined core+vendor sequence (from the FWTRACE/FRTRACE ordered diff + ufshcd core source, ufshcd_hba_execute_hce):
        // 1. HCE=0 FIRST (core's hba_stop runs before the vendor PRE notify), then SW_RST + config with the controller stopped, then HCE=1.
        // 2. FORCE_HCS choreography: preserve the found value (G#900) through the config phase, arm ALL auto-stops (G#DE0) at link_startup PRE, drop to G#9C0 only as the cal's first act. The DE0 window lets the mclk/M-PHY-APB domains physically gate while the link idles.
        // 3. CLKSTOP_CTRL is cleared ONCE, at link_startup PRE (after the DE0 write), not repeatedly.
        done(&mut r, step::CLOCKS);

        // Linux's probe prologue (FCORE trace): read IS, write the found value back (write-1-to-clear the pending UCCS from ABL's hibern8 command), and zero IE. ferros ran the whole bring-up with ABL's stale IE=G#201.
        let pending_is = self.read_reg(regs::IS);
        self.write_reg(regs::IS, pending_is);
        self.write_reg(0x24, 0); // IE = 0

        // Pinmux once, before the attempt loop (Linux's pinctrl does this at probe, outside the UFS sequence): ufs_rst_n + ufs_refclk_out to function 2, gph5-0 drive X3, no pull.
        {
            const GPH5CON: usize = 0x1306_0000;
            let con = unsafe { crate::mmio::read32(GPH5CON) };
            if r.gph5_con_before == 0 {
                r.gph5_con_before = con;
            }
            crate::ufs_cal::trace_write32(GPH5CON, (con & !0xFF) | 0x22);
            let drv = unsafe { crate::mmio::read32(0x1306_000C) };
            crate::ufs_cal::trace_write32(0x1306_000C, (drv & !0xF) | 0x2); // gph5-0 = X3
            let pud = unsafe { crate::mmio::read32(0x1306_0008) };
            crate::ufs_cal::trace_write32(0x1306_0008, pud & !0xF); // gph5-0 = no pull
            unsafe { core::arch::asm!("dsb sy") };
            r.gph5_con_after = unsafe { crate::mmio::read32(GPH5CON) };
            udelay(1_000); // let REFCLKOUT reach the device before reset/link
        }

        // (2s pristine-state runway tested 2026-08-18: identical FAIL=9 — wall-clock settle time is not the variable.)

        // Host enable + link startup, retried as a UNIT: on a failed DME_LINKSTARTUP, ufshcd re-runs the whole hba_enable (SW_RST, config, device reset, HCE cycle, cal) before trying again — a bare command retry on the same enable never recovers. We mirror that.
        let mut link_ok = false;
        let mut cal = ufs_cal::CalParams { available_lane: 2, connected_rx_lane: 1, active_rx_lane: 1 };
        for attempt in 1..=4u32 {
            r.linkstartup_tries = attempt;

            // HCE=0 first — core's hba_stop runs before the vendor PRE notify (ufshcd_hba_execute_hce).
            self.write_reg(regs::HCE, 0);
            let mut ok = false;
            for _ in 0..1_000_000u32 {
                if self.read_reg(regs::HCE) & 1 == 0 {
                    ok = true;
                    break;
                }
            }
            if !ok {
                fail!(r, step::HCE_OFF);
            }
            done(&mut r, step::HCE_OFF);

            // Vendor SW reset of link + UNIPRO logic (hce_enable PRE, controller stopped).
            self.hci_w(vs::SW_RST, vs::SW_RST_MASK);
            let mut ok = false;
            for _ in 0..1_000_000u32 {
                if self.hci(vs::SW_RST) & vs::SW_RST_MASK == 0 {
                    ok = true;
                    break;
                }
            }
            if !ok {
                fail!(r, step::SW_RST);
            }
            done(&mut r, step::SW_RST);

            // FORCE_HCS: RMW that clears only the M-PHY APB stop enable — on pristine G#900 this writes back G#900 exactly like Linux's observed no-op write. Do NOT force G#9C0 here.
            self.hci_w(vs::FORCE_HCS, self.hci(vs::FORCE_HCS) & !(1 << 10));

            // config_host — the vendor block, programmed against ABL's still-enabled controller. NEXUS_TYPE here, BEFORE the HCE cycle, marks every tag as a nexus transfer at enable time.
            // IA_TICK_SEL via read-modify-write, matching exynos_ufs_fit_aggr_timeout. SW_RST resets this register to G#1, so Linux's working value is G#10001 — forcing ABL's captured G#40010000 here wrote a stale pre-reset value.
            self.hci_w(vs::V2P1_CTRL, self.hci(vs::V2P1_CTRL) | 1 << 16);
            self.hci_w(vs::US_TO_CNT_VAL, 0xB2); // ABL's aggregation-timer count (ACLK MHz); unused by our polling driver
            self.hci_w(vs::DATA_REORDER, 0xA);
            self.hci_w(vs::TXPRDT_ENTRY_SIZE, vs::PRDT_PREFETCH_EN | 12);
            self.hci_w(vs::RXPRDT_ENTRY_SIZE, 12);
            self.hci_w(vs::UTRL_NEXUS_TYPE, 0xFFFF_FFFF);
            self.hci_w(vs::UTMRL_NEXUS_TYPE, 0xFFFF_FFFF);
            self.hci_w(vs::AXIDMA_RWDATA_BURST_LEN, vs::WLU_EN | (3 << 27) | 3); // WLU_EN | BURST_LEN(3), matching the reference re-link path
            self.hci_w(vs::IOP_ACG_DISABLE, self.hci(vs::IOP_ACG_DISABLE) & !1);
            self.unipro_w(unip::PA_DBG_OPTION_SUITE_1, unip::DBG_SUITE1_ENABLE);
            self.unipro_w(unip::PA_DBG_OPTION_SUITE_2, unip::DBG_SUITE2_ENABLE);
            done(&mut r, step::CONFIG_HOST);

            // Hardware-reset the UFS device via the dedicated reset_n line, then give it time to boot before asking for a link.
            self.hci_w(vs::GPIO_OUT, 0);
            udelay(5);
            self.hci_w(vs::GPIO_OUT, 1);
            r.gph5_dat = unsafe { crate::mmio::read32(0x1306_0004) }; // confirm the reset_n pad tracks GPIO_OUT
            udelay(10_000); // device settle after reset — Linux's trace shows ~5ms between reset and the link PRE writes
            done(&mut r, step::DEV_RESET);

            // HCE=1 (core's hba_start, after the vendor PRE completes).
            self.write_reg(regs::HCE, 1);
            let mut ok = false;
            for _ in 0..1_000_000u32 {
                if self.read_reg(regs::HCE) & 1 == 1 {
                    ok = true;
                    break;
                }
                udelay(1);
            }
            if !ok {
                fail!(r, step::HCE_ON);
            }
            done(&mut r, step::HCE_ON);

            // ufshcd_enable_intr(UFSHCD_UIC_MASK) — Linux writes IE=G#470 (UCCS + UIC power-mode bits) immediately after HCE=1, before the link PRE. IS latches regardless of IE, but this is a real register the working system programs differently at linkstartup.
            self.write_reg(0x24, 0x470);

            // Linux's schedule, not just its sequence: ~5ms passes between HCE=1 and the link PRE writes (GSA/KDN chatter fills it on Linux; the gap itself may be load-bearing).
            udelay(5_000);

            // link_startup PRE, Linux's exact order: arm ALL auto clock-stops (DE0 — the M-PHY/mclk domains may physically gate while the link idles), clear the forced stops, read lanes, thaw the CPort logger, layer error enables, re-write the PA debug option suites (the HCE cycle reset them).
            self.hci_w(vs::FORCE_HCS, 0xDE0);
            self.hci_w(vs::CLKSTOP_CTRL, self.hci(vs::CLKSTOP_CTRL) & !0x1F);
            // Linux holds the DE0 window ~1.8ms before the cal drops to 9C0 — long enough for the idle-detection auto-gates to actually STOP and restart the mclk/M-PHY-APB domains. Blowing through in microseconds may skip the stop/restart entirely.
            udelay(2_000);
            let _avail_tx = self.unipro(0x3080); // PA_AVAILTXDATALANES — Linux reads both
            r.avail_rx = self.unipro(unip::PA_AVAILRXDATALANES);
            cal.available_lane = if r.avail_rx == 2 { 2 } else { 1 };
            done(&mut r, step::LANES);
            self.hci_w(0x114, 0x22); // CPort logger type (__thaw_cport_logger)
            self.hci_w(0x110, 1); // CPort logger enable
            self.hci_w(vs::ERROR_EN_DL_LAYER, 0x8000_2020);
            self.hci_w(vs::ERROR_EN_N_LAYER, 0x8000_0007);
            self.hci_w(vs::ERROR_EN_T_LAYER, 0x8000_0017);
            self.unipro_w(unip::PA_DBG_OPTION_SUITE_1, unip::DBG_SUITE1_ENABLE);
            self.unipro_w(unip::PA_DBG_OPTION_SUITE_2, unip::DBG_SUITE2_ENABLE);

            // Cal's first act, per Linux's trace: FORCE_HCS DE0 -> 9C0 (re-enable mclk + M-PHY APB access for the PMA writes). Then pre-link cal, then clear stale UIC error state so this attempt's codes are its own.
            self.hci_w(vs::FORCE_HCS, 0x9C0);
            r.cal_timeouts = (r.cal_timeouts & !0xFF) | (ufs_cal::pre_link(cal) & 0xFF);
            done(&mut r, step::PRE_LINK);
            // Capture the clock/refclk state the device depends on to respond to link startup.
            r.clkstop_ctrl = self.hci(vs::CLKSTOP_CTRL);
            r.force_hcs = self.hci(vs::FORCE_HCS);
            r.mphy_refclk_sel = self.hci(0x108);
            r.cmu_qch = unsafe { crate::mmio::read32(0x1300_30C4) };
            r.cmu_unipro_gate = unsafe { crate::mmio::read32(0x1300_2110) };
            // (PCS readback diag moved to AFTER the linkstartup attempt — Linux does NOTHING between cal end and the UIC command; our AUX-window pokes and IS blast were extra divergences in that gap.)

            // THE FCORE-TRACE DISCOVERY: Linux never issues DME_LINKSTARTUP at G#9C0 — right before the UIC command it re-arms MPHY_APBCLK_STOP_EN (bit10) and fires at G#DC0. The combined trace shows the rule everywhere: G#9C0 only brackets M-PHY APB (PMA/PCS) access windows; G#DC0 for actual link operation. With the APB config clock forced on, the M-PHY appears to stay held in its configuration interface — arming the auto-stop lets the APB domain gate when idle, releasing the PHY to mission mode so the transmitter actually runs. Firing at 9C0 (all previous attempts) = device silent, MXGR=0, no PHY error — our exact signature.
            self.hci_w(vs::FORCE_HCS, 0xDC0);
            // DOES DC0 STICK? Read B4 straight back. The Linux-vs-ferros READ diff shows ferros never reads DE0/DC0 back — if bit10 (MPHY_APBCLK_STOP_EN) is gated/read-only in ferros's context, the M-PHY never releases to mission mode. force_hcs_readback low16 = actual B4 after the DC0 write.
            r.force_hcs = (r.force_hcs & 0xFFFF_0000) | (self.hci(vs::FORCE_HCS) & 0xFFFF);
            // Linux fires DME_LINKSTARTUP immediately after cal — no settle delay.
            match self.uic_cmd(uic::DME_LINKSTARTUP, 0, 0, 0) {
                Ok(0) => {
                    r.linkstartup_res = 0;
                    link_ok = true;
                }
                Ok(code) => r.linkstartup_res = code,
                Err(()) => r.linkstartup_res = 0xFFFF_FFFF,
            }
            // PCS readback diag, now safely after the attempt (state no longer sacred). PCS is M-PHY APB — if the DC0 write actually landed (bit10 armed) this read bus-hangs the AP, so open the 9C0 window first exactly like Linux brackets its own PCS access. The suspected hang of the first DC0-readback build was this line running at a truly-armed DC0.
            self.hci_w(vs::FORCE_HCS, 0x9C0);
            let pcs_2094 = ufs_cal::read_pcs(ufs_cal::RX_LANE0, 0x2094) & 0xFF; // expect G#F6
            let pcs_20bc = ufs_cal::read_pcs(ufs_cal::RX_LANE0, 0x20BC) & 0xFF; // expect G#79
            let pcs_22a4 = ufs_cal::read_pcs(ufs_cal::TX_LANE0, 0x22A4) & 0xFF; // expect G#02
            r.pcs_readback = pcs_2094 | (pcs_20bc << 8) | (pcs_22a4 << 16);
            // UNIPRO-level forensics for the last attempt (success or failure).
            r.ls_cnf = self.unipro(0x7854); // DME_LINKSTARTUP_CNF_RESULT
            r.dme_err = self.unipro(0x7B20); // DME_INTR_ERROR_CODE
            r.pa_state = self.unipro(0x15C); // DBG_PA_CTRLSTATE
            r.pa_tx_state = self.unipro(0x160); // DBG_PA_TX_STATE
            r.uecpa = self.read_reg(0x38);
            // UEC family (each clear-on-read): DL G#3C, N G#40, T G#44, DME G#48. Pack the low bytes.
            let uecdl = self.read_reg(0x3C) & 0xFF;
            let uecn = self.read_reg(0x40) & 0xFF;
            let uect = self.read_reg(0x44) & 0xFF;
            let uecdme = self.read_reg(0x48) & 0xFF;
            r.uec_pack = uecdl | (uecn << 8) | (uect << 16) | (uecdme << 24);
            if link_ok {
                break;
            }
            udelay(100_000);
        }
        // Analog capture at the post-linkstartup point (PWM-G1 on success, failed-state on failure) — same instant as the debug kernel's FPMA dump. Diff isolates any M-PHY analog delta.
        self.dump_pma_full();
        if !link_ok {
            fail!(r, step::LINKSTARTUP);
        }
        done(&mut r, step::LINKSTARTUP);

        // 10. Device present.
        let mut ok = false;
        for _ in 0..1_000_000u32 {
            if self.read_reg(regs::HCS) & regs::HCS_DP != 0 {
                ok = true;
                break;
            }
        }
        r.hcs_after_link = self.read_reg(regs::HCS);
        if !ok {
            fail!(r, step::DEVICE_PRESENT);
        }
        done(&mut r, step::DEVICE_PRESENT);

        // 11. Post-link cal with the lane picture the link negotiated.
        self.unlock_clocks();
        r.conn_rx = self.unipro(unip::PA_CONNECTEDRXDATALANES);
        r.active_rx = self.unipro(unip::PA_ACTIVERXDATALANES);
        cal.connected_rx_lane = r.conn_rx;
        cal.active_rx_lane = r.active_rx;
        r.cal_timeouts |= (ufs_cal::post_link(cal) & 0xFF) << 8;
        self.hci_w(vs::FORCE_HCS, 0xDC0); // cal window closed — back to mission mode (M-PHY APB auto-stop armed) for transfers
        done(&mut r, step::POST_LINK);

        // 12. Transfer + task-management lists (standard make_hba_operational).
        let utmrl = &raw const UTMRL_BUF as usize as u64;
        self.write_reg(regs::UTMRLBA, utmrl as u32);
        self.write_reg(regs::UTMRLBAU, (utmrl >> 32) as u32);
        self.write_reg(regs::UTMRLRSR, 1);
        self.init_transfer_list();
        done(&mut r, step::LISTS);

        // 13. NOP OUT — the device just came out of hardware reset, so give it retries.
        let mut nop_ocs = 0xFFu8;
        for attempt in 1..=8u32 {
            r.nop_tries = attempt;
            let (ocs, rsp, _) = self.send_nop();
            nop_ocs = ocs;
            if ocs == ocs::SUCCESS && rsp == upiu::NOP_IN {
                break;
            }
            udelay(20_000);
        }
        r.nop_ocs = nop_ocs as u32;
        if nop_ocs != ocs::SUCCESS {
            fail!(r, step::NOP);
        }
        done(&mut r, step::NOP);

        // 14. fDeviceInit: set the flag, poll until the device clears it (boot LUN scan etc).
        let (set_ocs, _) = self.query_flag(0x81, 0x06, 0x01);
        r.fdev_ocs = set_ocs as u32;
        if set_ocs != ocs::SUCCESS {
            fail!(r, step::FDEVICEINIT);
        }
        let mut ok = false;
        for poll in 1..=512u32 {
            r.fdev_polls = poll;
            let (ocs, val) = self.query_flag(0x01, 0x05, 0x01);
            if ocs == ocs::SUCCESS && val & 1 == 0 {
                ok = true;
                break;
            }
            udelay(4_000);
        }
        if !ok {
            fail!(r, step::FDEVICEINIT);
        }
        done(&mut r, step::FDEVICEINIT);

        // 15+16. Power-mode change to FAST HS-G4 x2, series B. Failure past this point is non-fatal: the link still works at PWM-G1.
        self.unlock_clocks(); // 9C0: open the M-PHY APB window for the pmc cal
        r.cal_timeouts |= (ufs_cal::pre_pmc_hs_b(cal) & 0xFF) << 16;
        self.hci_w(vs::FORCE_HCS, 0xDC0); // cal window closed — DME commands run in mission mode
        done(&mut r, step::PMC_CAL);
        let lanes = if r.conn_rx == 2 { 2 } else { 1 };
        let sets: [(u32, u32); 8] = [
            (pa::ACTIVETXDATALANES, lanes),
            (pa::ACTIVERXDATALANES, lanes),
            (pa::TXGEAR, 4),
            (pa::RXGEAR, 4),
            (pa::TXTERMINATION, 1),
            (pa::RXTERMINATION, 1),
            (pa::HSSERIES, 2),
            (pa::PWRMODE, 0x11), // FAST_MODE rx | tx — must be last, triggers the change
        ];
        self.write_reg(regs::IS, regs::IS_UPMS);
        for (i, &(attr, val)) in sets.iter().enumerate() {
            if let Err(code) = self.dme_set(attr, 0, val) {
                r.pmc_set_fail = (((i + 1) as u32) << 8) | (code & 0xFF);
                r.fail_step = step::PMC;
                r.hcs_final = self.read_reg(regs::HCS);
                return r;
            }
        }
        let mut ok = false;
        for _ in 0..1_000_000u32 {
            if self.read_reg(regs::IS) & regs::IS_UPMS != 0 {
                self.write_reg(regs::IS, regs::IS_UPMS);
                ok = true;
                break;
            }
        }
        r.hcs_final = self.read_reg(regs::HCS);
        r.upmcrs = (r.hcs_final >> 8) & 0x7;
        if !ok || r.upmcrs != 1 {
            fail!(r, step::PMC);
        }
        done(&mut r, step::PMC);
        // Zuma post_pmc tables are empty with AH8 cal off — nothing to do.

        r
    }
}
