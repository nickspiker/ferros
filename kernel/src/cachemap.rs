//! The static cache map (KERNEL.md, Execution Model): one identity translation table, written once at boot, so ferros's own working memory is cacheable.
//!
//! It translates nothing (virtual = physical) and isolates nothing — isolation is compiled masking plus EL0. It exists because on ARM, with the MMU off, every data access is Device memory: no data cache, exclusives (atomics) not guaranteed, unaligned accesses fault. Measured on husky with the MMU off: a 4 MiB copy in 157 ms, BLAKE3 at 1.6 MB/s.
//!
//! Layout (4 KiB granule, 48-bit VA since docs/NO-CEILINGS.md step 2, walk starts at level 0; level 0's first entry is the level-1 table that was the whole table under the 39-bit VA, so everything below 512 GiB kept its address):
//! - Every 1 GiB block is Device-nGnRnE, exactly what the MMU-off world was, so nothing outside the window changes and nothing there is ever speculatively touched (secure carveouts stay safe).
//! - The GiB holding the window gets a level-2 table: the window's 2 MiB blocks are Normal write-back; the rest stay Device.
//! - The 2 MiB blocks holding the device DMA buffers (`.bss.dma`) get level-3 tables: those 4 KiB pages are Normal non-cacheable, so DMA never needs cache maintenance. The one exception is UFS's 1 MiB run bounce (process.rs `UFS_RUN`, 2026-11-11): Normal write-back, kept right by the cache upkeep every UFS command already does around its data.
//! - DMA_POOL (cold only): 2 MiB of Normal non-cacheable memory a driver process reaches directly (EL0 read/write, never executable at any level) — the memory its device DMAs into (rings, buffers). It is granted like hardware (process.rs `DMA`), and the device's IOMMU/S2MPU window is meant to cover exactly it, so the device reaches nothing else.
//!
//! The window is ferros's image, stack, heap, staging slot and the heap's second region: 64 MiB from DRAM base to the display framebuffer on a cold boot, or the whole 12 MiB handoff carveout (0x9240_0000..0x9300_0000, tpu_fw_reserved after it).
//!
//! VHE (HCR_EL2.E2H + TGE, where the cores have it): the kernel runs as an EL2 host and processes run at EL0 under this same table, so a process gets cached memory and working atomics. The table then also carries one static split, never changed per process: EL0 may touch only the arc pool (POOL) and may execute only there; EL2 may not execute pool code (and architecturally can't anyway: privileged execution of EL0-writable memory is always a permission fault in the EL2&0 regime); the kernel, MMIO, DMA pages and the staging slot are EL2-only, so dev RUN payloads still execute at EL2 from the slot. Spawning a process copies its staged code into its arc in the pool. Isolation between processes stays compiled masking (KERNEL.md, Execution Model).
//! Switching E2H changes the layout of several EL2 registers — CPTR_EL2 then reads in CPACR form, where an unset FPEN traps FP/SIMD at EL2 and the kernel's own memcpy would fault — so the switch sets FPEN explicitly, and RELOAD restores the boot HCR_EL2/CPTR_EL2 before handing over.

use core::arch::asm;

#[repr(C, align(4096))]
struct Table([u64; 512]);

/// Level 0 (docs/NO-CEILINGS.md step 2): entry 0 is `L1`, the first 512 GiB, every address ferros had before; entries 1 to 511 the arcs' windows (`ARC_VA`), each a level-1 table taken from the pool when the first window maps a frame under it (`tables_ready`).
static mut L0: Table = Table([0; 512]);
static mut L1: Table = Table([0; 512]);
static mut L2: Table = Table([0; 512]);
/// The level-2 table for the GiB above the window's (G#C000_0000-G#FFFF_FFFF): every 2 MiB block Device, as the 1 GiB block was, except the surfaces, sprites and canvas.
static mut L2_HI: Table = Table([0; 512]);
/// Level 2 for the first GiB (the MMIO below the window): Device blocks, EL2-only, except the USB controller's block, which EL0 may reach (`USB_REGS`).
static mut L2_LO: Table = Table([0; 512]);
static mut L3: [Table; 2] = [Table([0; 512]), Table([0; 512])];
/// Level 3 for the IPC window's first 2 MiB: its pages Device, as the block was, except the TX ring's (`MODEM_TX_NC`), Normal non-cacheable.
static mut L3_MODEM: Table = Table([0; 512]);

/// The arcs' virtual windows (ARCS.md, 2026-11-11): every process's arc is a window of addresses here, its 2 MiB slots mapped to frames of the pool wherever they lie (frames.rs), so an arc grows by mapping more and moves by remapping, and no process ever sees an address change. From 512 GiB to 256 TiB since docs/NO-CEILINGS.md step 2 (owner, 2026-11-23: "all yes"), level 0's entries past its first: above every address the SoC decodes on either board (DRAM ends at G#B_0000_0000). Until then 64 GiB from G#40_0000_0000 inside the 39-bit space, which every growing image's window would have spent a few at a time once windows hold what the device holds. Its tables (a level-1 table each 512 GiB, a level-2 table each GiB) are taken from the pool as a frame is first mapped under them (`tables_ready`) and kept for the boot, so addresses cost nothing until they hold a frame. Until 2026-11-11 arcs were the physical pools themselves, identity-mapped (POOL's and POOL_BIG's own level-3 tables, which this replaces).
/// Why windows and not a base register for every mode (ARCS.md proposed fixed and ring move by x28 alone): masked code keeps only the low bits of a data pointer, but its code pointers are whole addresses (return addresses on its stack, the vtables its relocations filled, function pointers), and a branch is not masked, so after a copy to a new base the first `ret` would jump into the old frames.
pub const ARC_VA: (usize, usize) = (1 << 39, 1 << 48);

/// The windows' tables: 4 KiB each, cut from a frame of the pool taken when the last one is used up, zeroed as they are given, kept for the boot (a window freed leaves its tables for the next window over the same addresses). Under the kernel lock, as every arc's making and growth is.
struct Tables {
    /// The frame tables are cut from now (its physical address, the kernel's own mapping of it), 0 before the first.
    frame: usize,
    /// Tables given from it.
    used: usize,
    /// Frames taken for tables (diagnostics).
    frames: usize,
}
static mut TABLES: Tables = Tables { frame: 0, used: 0, frames: 0 };

/// A zeroed 4 KiB table from `TABLES`, None when the pool has no frame left for a new run of them.
fn table_take() -> Option<usize> {
    let t = unsafe { &mut *(&raw mut TABLES) };
    if t.frame == 0 || t.used == MIB2 / PAGE {
        let f = crate::frames::take()?;
        t.frame = crate::frames::pa(f);
        t.used = 0;
        t.frames += 1;
    }
    let a = t.frame + t.used * PAGE;
    t.used += 1;
    unsafe { core::ptr::write_bytes(a as *mut u8, 0, PAGE) };
    Some(a)
}

/// Frames the windows' tables hold (diagnostics).
pub fn table_frames() -> usize {
    unsafe { (*(&raw const TABLES)).frames }
}

/// The table an entry points at, None while it is invalid.
fn next_table(e: u64) -> Option<usize> {
    (e & 3 == TABLE_OR_PAGE).then_some((e & OA) as usize)
}

/// Every level-1 and level-2 table the window slots in `[lo, hi)` (inside `ARC_VA`) walk thru, made where missing. False when the pool has no frame for one: nothing is mapped then, and the tables made so far stay for the next try. Before `map_slot` over a range it has not mapped before.
pub fn tables_ready(lo: usize, hi: usize) -> bool {
    let l0 = unsafe { &mut (*(&raw mut L0)).0 };
    let mut g = lo & !(GIB - 1);
    while g < hi {
        let e0 = &mut l0[g >> 39];
        let l1 = match next_table(*e0) {
            Some(t) => t,
            None => {
                let Some(t) = table_take() else { return false };
                *e0 = t as u64 | TABLE_OR_PAGE;
                t
            }
        };
        let e1 = unsafe { &mut (*(l1 as *mut [u64; 512]))[(g >> 30) & 511] };
        if next_table(*e1).is_none() {
            let Some(t) = table_take() else { return false };
            *e1 = t as u64 | TABLE_OR_PAGE;
        }
        g += GIB;
    }
    // The new tables written before any core walks them (an entry going from invalid to valid needs no invalidation).
    mapped();
    true
}

/// The level-2 table window slot `va` walks thru, None while its level-1 or level-2 table has not been made.
fn slot_l2(va: usize) -> Option<usize> {
    let l1 = next_table(unsafe { (*(&raw const L0)).0[va >> 39] })?;
    next_table(unsafe { (*(l1 as *const [u64; 512]))[(va >> 30) & 511] })
}
/// Level 2 for the GiBs from G#8_0000_0000 (husky's high bank) that hold frames: the frames Normal and the kernel's alone (it zeroes, copies and scrubs them by their own addresses), every other 2 MiB block Device, as the 1 GiB block was.
static mut L2_DRAM: [Table; 16] = [const { Table([0; 512]) }; 16];
/// The first GiB `L2_DRAM` covers.
const DRAM_GIB0: usize = 32;

unsafe extern "C" {
    static __dma_start: u8;
    static __dma_end: u8;
}

#[cfg(not(shim_handoff))]
const WINDOW: (usize, usize) = (0x8000_0000, 0x8400_0000);
/// Discard any stale lines over the heap's second region (left by the loader) before the heap uses it: `enable` leaves it out to keep its 26 MiB of line-by-line invalidation off the boot path. Nothing may have touched the region yet.
#[cfg(not(shim_handoff))]
pub fn heap2_prepare() {
    unsafe {
        asm!("dsb sy");
        // Not the copy the kernel keeps at the region's start (`heap2`): it is written whole before it is read, and it is the next restart's image.
        let (mut a, end) = heap2();
        while a < end {
            asm!("dc ivac, {}", in(reg) a);
            a += 64;
        }
        asm!("dsb sy");
    }
}

/// The kernel heap's second region (cold only): the window's top above the staging slot (STAGE G#8208_0000 + its 4 MiB, to the next 2 MiB) up to the display framebuffer. The first 12 MiB heap sits between the image and the arc pool and cannot grow; storing a 2.78 MB value needs a vault working set several times its size, and ran the heap out (2026-10-26).
#[cfg(not(shim_handoff))]
pub const HEAP2: (usize, usize) = (0x8260_0000, 0x8300_0000);
/// The heap's second region as the heap gets it: `HEAP2` less what the kernel keeps at its start for its own restart (restart.rs `keep`; nothing on a boot that keeps none, so the whole region then).
#[cfg(not(shim_handoff))]
pub fn heap2() -> (usize, usize) {
    (HEAP2.0 + crate::restart::kept(), HEAP2.1)
}
/// The window's 2 MiB blocks in `[lo, hi)` made read-only (`ro`) or the kernel's to write again, never executable either way: the kernel's kept copy (restart.rs), sealed once it is written so no stray store of the kernel's own can change the image the next restart runs, and opened again only by the hand-over.
/// Only the permission bits of a valid block change (same address, same size, same memory type), which needs no break before make; every core's TLB forgets the blocks before this returns.
#[cfg(not(shim_handoff))]
pub fn seal(lo: usize, hi: usize, ro: bool) {
    let v = vhe();
    let l2 = unsafe { &mut (*(&raw mut L2)).0 };
    let mut a = lo;
    while a < hi {
        l2[(a / MIB2) % 512] = frame_block(v, a) | if ro { AP_RO } else { 0 };
        a += MIB2;
    }
    unsafe {
        asm!("dsb ish");
        let mut a = lo;
        while a < hi {
            // The kernel's regime is EL2's own without VHE, and the EL1 form names it with VHE (as `surface_unmapped`).
            if v {
                asm!("tlbi vae1is, {x}", x = in(reg) (a as u64) >> 12);
            } else {
                asm!("tlbi vae2is, {x}", x = in(reg) (a as u64) >> 12);
            }
            a += MIB2;
        }
        tlbi_done();
    }
}
/// The end of the RELOAD/RUN staging slot (service.rs `Boot::stage`, the link base plus 32 MiB): the memory up to the heap's second region, where a kernel is staged for RELOAD's MMU-off copy and a RUN payload executes at EL2. A REAL bound of that memory (docs/NO-CEILINGS.md step 4): every other staged image lies in the kernel heap at its own length.
#[cfg(not(shim_handoff))]
pub const STAGE_END: usize = HEAP2.0;
/// The handoff's slot (G#92A0_0000) ends where its frame pool begins.
#[cfg(shim_handoff)]
pub const STAGE_END: usize = POOL.0;
#[cfg(shim_handoff)]
const WINDOW: (usize, usize) = (0x9240_0000, 0x9300_0000);
/// The first range of the frame pool (frames.rs; until 2026-11-11 the page pool of arcs, EL0-accessible): kernel-only Normal memory now, reached by processes only through their windows (ARC_VA). A power of two aligned to its size, clear of the kernel image/stack/heap and the staging slot. Cold: 16 MiB at G#8300_0000, the top of the window, taken from the heap's second region (2026-10-26: the 8 MiB at G#8100_0000 held four guarded 1 MiB arcs — display, map, WiFi, IP — and refused the fifth process; G#8100_0000-G#8180_0000 is free now). Was: 8 MiB at G#8100_0000 (heap ends below it; staging slot G#8208_0000) — big enough for a driver process carrying multi-MiB firmware. Handoff (oracle only): 2 MiB at G#92C0_0000 (slot G#92A0_0000, stub G#92E8_0000).
#[cfg(not(shim_handoff))]
pub const POOL: (usize, usize) = (0x8300_0000, 0x8400_0000);
#[cfg(shim_handoff)]
pub const POOL: (usize, usize) = (0x92C0_0000, 0x92E0_0000);

/// The second range of the frame pool (frames.rs; until 2026-11-11 the big arc pool, cold only): 320 MiB of Normal write-back DRAM at G#A000_0000, kernel-only 2 MiB blocks of the window's GiB table, processes reaching its frames through their windows (ARC_VA). Until then it held arcs of 16 MiB and up (a std process: Photon's heap, a fluor frame's scratch), where the 16 MiB page pool holds the small ones and the masked ones. Nothing in the device tree reserves G#9800_0000-G#C000_0000 (the TPU, GSA and modem carveouts sit below G#9740_0000 and from G#C000_0000; ferros-ref soc-gs dts, 2026-10-27); W^X lives in each frame's own level-3 table now.
#[cfg(not(shim_handoff))]
pub const POOL_BIG: (usize, usize) = (0xA000_0000, 0xB400_0000);

/// The cellular modem's shared memory, EL0-accessible Device memory for its driver process (process.rs DMA `modem-pktproc`, `modem-ipc`, `modem-msi`; zuma-rmem.dtsi carveouts): pktproc's rings and packet buffers (32 MiB), the IPC region (legacy rings, handover block, ROM image; 4 MiB), the MSI and boot-register page. Device, as the kernel's own view of them: the CP writes them over PCIe and no cache line may hide that. 2 MiB aligned, in the GiB above the window.
/// The fourth, `modem-gnss`: cp_rmem's last 4 MiB, `GNSS_FW` (zuma-cp-s5300-sit.dtsi), where the driver copies the 8a's GNSS firmware for the CP to load into the KEPLER core (GPS.md "The core is the CP's"); a window of its own, as the IPC one cannot grow to it and stay a power of two.
/// One part of it is not Device: `MODEM_TX_NC`.
pub const MODEM_WINDOWS: [(usize, usize); 4] = [(0xE800_0000, 0xEA00_0000), (0xEA40_0000, 0xEA80_0000), (0xF620_0000, 0xF640_0000), (0xEAC0_0000, 0xEB00_0000)];
/// The legacy RAW TX ring (IPC + G#3000 to IPC + G#20_0000: payloads/modem `TX_RING`, cpif `legacy_raw_buffer_offset` and `legacy_raw_txq_size`), Normal non-cacheable for the modem's driver, the rest of the IPC window's first 2 MiB staying Device (`L3_MODEM`).
/// Only the AP writes it and the CP only reads it (the boot channel's 98 MB of firmware, then the remote-file service's frames), so no cache line could hide anything even cached; non-cacheable lets the core gather a run of stores into whole bursts where Device-nGnRnE sent each 8-byte store alone and waited for its write response (the Pro, 2026-11-12: MAIN's 98 MB took 1857 ms "into the ring", 26 MB/s for the whole section).
/// Android maps all of IPC Normal cacheable with PCIe IO coherency (zuma-cp-s5300-sit.dtsi `region,cached = <1>`, cpif shm_ipc.c `cp_shmem_get_region`; `txq_write` copies with memcpy and no barrier but the head's); write-combining is what cpif gives every region it maps uncached (`cp_shmem_get_nc_region`: `pgprot_writecombine`).
/// The cursors, message words and handover block (the first G#3000) and the RX ring the CP writes stay Device, so every read of what the CP wrote is still a fresh, ordered read; the driver orders the ring's stores before the head's write with `dsb sy` (payloads/modem `publish`, `ring_frame`).
pub const MODEM_TX_NC: (usize, usize) = (0xEA40_3000, 0xEA60_0000);
/// The USB controller's registers (DWC3, G#1121_0000, 64 KiB), EL0 Device memory for the USB driver process (USB.md: USB out of the kernel), its 2 MiB block mapped as the modem's windows are: nothing else lives in G#1120_0000-G#1140_0000 (zuma device tree). Granted as `usb-regs`.
pub const USB_REGS: (usize, usize) = (0x1120_0000, 0x1140_0000);
/// The USB driver's DMA memory (cold only): 8 MiB of EL0 read/write memory, 8 MiB aligned: the controller's event ring, TRBs and buffers (ferros_hal::usb::UsbMem, the run buffer) in the first 2 MiB, Normal non-cacheable (`USB_DMA_NC`); a PT command assembled in the 6 MiB after (payloads/usb), cacheable. No reserved-memory node of the device tree lies below G#9000_0000, so this is ferros's own: above the camera's diagnostic buffers (which end at G#8B10_0000), up to the display's dither phases (G#8C00_0000). Granted as `usb-dma`.
#[cfg(not(shim_handoff))]
pub const USB_DMA: (usize, usize) = (0x8B80_0000, 0x8C00_0000);
/// How much of `USB_DMA`, from its start, is non-cacheable: the controller's block and the run buffer, which the controller reads and writes. The rest is the driver's command area, which only the CPU touches (the process, and the kernel copying a command out), so it is Normal cacheable, EL0, never executable: decoding 2 MiB of packets straight out of non-cacheable memory took the process 2.2 s of CPU (2026-10-31).
pub const USB_DMA_NC: usize = 2 << 20;
/// The AoC's IPC control block and its services' rings (aoc.rs IPC: the carve-out at G#9400_0000 plus G#1C0_0000), EL0 Device memory for the sensors process (KERNEL-OUT.md move 4): com.google.usf's rings lie in its first G#85000 bytes. The rest of the carve-out (the firmware, its heap) stays the kernel's. Granted as `aoc-ipc`.
pub const AOC_IPC: (usize, usize) = (0x95C0_0000, 0x95E0_0000);
/// The AoC's audio rings, past `AOC_IPC` (measured on the Pro 2026-11-22 by the audio service's PROBE, offsets from the IPC block at G#95C0_0000: `audio_playback5` 4 MiB at G#17C000, so G#95D7_C000 to G#9617_C000, across the end of `AOC_IPC` and across G#9600_0000; `audio_capture0` 92160 bytes at G#EA0000, so G#96AA_0000 to G#96AB_6800; both inside the carve-out, which ends at G#9700_0000). EL0 Device memory, granted to the audio service alone as `aoc-play-lo`, `aoc-play-hi` and `aoc-capture` (docs/AUDIO.md "The rings' windows").
/// WHY these sizes (approved by the coordinator for the owner, 2026-11-22): a process reaches a granted region thru its handle, base plus an offset masked to the size, which needs a power of two aligned to itself (SANDBOX.md "Handles"). The playback ring straddles G#9600_0000, a 32 MiB boundary, so one window holding it whole would be 64 MiB (G#9400_0000 to G#9800_0000: the whole carve-out and past it); growing `AOC_IPC` instead would take the masked sensors process's handle with it. So the ring is reached thru two windows, each word thru the one that holds it: 4 MiB at G#95C0_0000 (a superset of `AOC_IPC`) and 2 MiB at G#9600_0000; and the capture ring thru 1 MiB at G#96A0_0000. The tradeoff: the rest of those 7 MiB past the rings is the AoC's heap (the firmware's own buffers, the other services' queues and rings), which the audio service can now read and write as well as its rings. The audio service is ferros's own OS process, the same trust class as the sensors process, which already holds `aoc-ipc`; this is the smallest overreach the power-of-two handles allow. The AoC's firmware image (the carve-out's first G#1C0_0000) stays the kernel's.
pub const AOC_PLAY_LO: (usize, usize) = (0x95C0_0000, 0x9600_0000);
pub const AOC_PLAY_HI: (usize, usize) = (0x9600_0000, 0x9620_0000);
pub const AOC_CAPTURE: (usize, usize) = (0x96A0_0000, 0x96B0_0000);
/// The AoC's AAudio heaps (2026-11-24, docs/AUDIO.md "What Android sends"): Android's MMAP streams play from and record into buffers the AP hands the AoC with CMD_MEM_MAP_REGION, inside the two heaps ferros declares to the firmware at its start (aoc.rs `parameters`, keys G#100C to G#100F): the capture heap, 64 KiB at G#96BE_C000, and the playback heap, 16 KiB at G#96BF_C000, under the 4 MiB sensor heap at the carve-out's top (G#96C0_0000 to G#9700_0000). EL0 Device memory, granted to the audio service alone as `aoc-heaps`.
/// WHY these bounds (AGENT.md rule 0): a granted region is reached thru a handle, base plus an offset masked to its size, so it must be a power of two aligned to itself (SANDBOX.md "Handles"). The two heaps together span G#96BE_C000 to G#96C0_0000 (80 KiB); the smallest aligned power of two holding them is 128 KiB at G#96BE_0000.
/// PROOF: G#96BE_0000 is a multiple of G#2_0000, and G#96BE_0000 + G#2_0000 = G#96C0_0000, the sensor heap's start, so the window ends exactly where the heaps end and reaches none of the sensor heap; the 48 KiB below the capture heap (G#96BE_0000 to G#96BE_C000) is more of the AoC's own carve-out heap, the class of memory `aoc-capture` already reaches. It lies in the 2 MiB block the static map already gives EL0 as Device memory for `AOC_CAPTURE` (the assert below), so the map is unchanged.
pub const AOC_HEAPS: (usize, usize) = (0x96BE_0000, 0x96C0_0000);
const _: () = assert!(AOC_HEAPS.0 % (AOC_HEAPS.1 - AOC_HEAPS.0) == 0 && (AOC_HEAPS.1 - AOC_HEAPS.0).is_power_of_two() && AOC_HEAPS.0 / MIB2 == AOC_CAPTURE.0 / MIB2 && (AOC_HEAPS.1 - 1) / MIB2 == AOC_CAPTURE.0 / MIB2, "aoc-heaps: a power of two aligned to itself, inside the 2 MiB block the capture window's map already gives EL0");
#[cfg(shim_handoff)]
pub const USB_DMA: (usize, usize) = (0, 0);
#[cfg(shim_handoff)]
pub const POOL_BIG: (usize, usize) = (0, 0);

/// The GPU's registers (Mali-G715 at G#1F00_0000, 16 MiB: zuma-gpu.dtsi `reg`; its doorbell pages inside, from G#1F08_0000), EL0 Device memory for the GPU driver process (GPU.md), mapped as the USB controller's block is: nothing else lives in G#1F00_0000-G#2000_0000. Granted as `gpu-regs`.
pub const GPU_REGS: (usize, usize) = (0x1F00_0000, 0x2000_0000);
/// The GPU's memory (cold only): 32 MiB of Normal non-cacheable, EL0 read/write memory the GPU driver process and the GPU share — the MCU's firmware sections, the GPU's page tables, the shared interface, rings and buffers. Non-cacheable because the GPU does not snoop the CPU's caches (GPU.md). The top 32 MiB of what was the big arc pool, just below the secure DRAM carveout at G#B600_0000 (cbff939; it is in no reserved-memory node, so the device tree does not show it: the first gpu-mem, at G#B800_0000 inside it, took writes silently and aborted every read, 2026-11-04). The GPU's S2MPU lets it reach this and nothing else (s2mpu::fence_gpu). Granted as `gpu-mem`.
#[cfg(not(shim_handoff))]
pub const GPU_MEM: (usize, usize) = (0xB400_0000, 0xB600_0000);
/// Its last 2 MiB is Normal write-back on the CPU's side, the rest non-cacheable: where the GPU's I/O coherency (ACE-Lite, COHERENCY_FEATURES G#1) is tried, the CPU writing through its caches and the GPU snooping them (GPU.md "Coherency"). The GPU driver's allocator stays below it.
#[cfg(not(shim_handoff))]
pub const GPU_SNOOP: usize = GPU_MEM.1 - (2 << 20);
#[cfg(shim_handoff)]
pub const GPU_SNOOP: usize = 0;
/// The fourth range of the frame pool (cold only; frames.rs), 128 MiB: the layer arena from 2026-11-05 (GPU.md "Layers": where the GPU wrote compute-dense layers and the CPU composed them; cut into blocks for its clients on 2026-11-12) until 2026-11-13, when a client's GPU memory became frames taken on demand (`GPUB_VA`): the fixed arena held a kist to what the system's clients and the kists started first left it (Mahere 32 or 64 MiB of the 128 to 384 its map wants at full detail). Kernel-only 2 MiB blocks like the other ranges. Free DRAM: the device tree reserves nothing in G#9800_0000-G#A000_0000 (USB's 4 MiB end at G#9740_0000), and memblock holds it plain memory on both boards (G#9740_0000-G#B61F_FFFF, no reservation; akita's in BOARDS.md "Memory map" since 2026-11-12).
#[cfg(not(shim_handoff))]
pub const POOL_LAYERS: (usize, usize) = (0x9800_0000, 0xA000_0000);
#[cfg(shim_handoff)]
pub const POOL_LAYERS: (usize, usize) = (0, 0);
#[cfg(shim_handoff)]
pub const GPU_MEM: (usize, usize) = (0, 0);

/// Device DMA memory for driver processes (see the module doc): cold G#8180_0000, the 2 MiB above the pool, below the reload stub (G#8207_0000). None on the handoff path.
#[cfg(not(shim_handoff))]
pub const DMA_POOL: (usize, usize) = (0x8180_0000, 0x81A0_0000);
#[cfg(shim_handoff)]
pub const DMA_POOL: (usize, usize) = (0, 0);

/// The display's framebuffers (cold only): 32 MiB of Normal non-cacheable, EL0 read/write memory above the window (two WQHD BGRX8888 surfaces of 15.3 MiB), the DPU's DMA target once ferros stops painting on ABL's splash surface. Granted as the DMA region `display-fb`. Free DRAM on a cold boot: Linux's image would be here, and the first reserved carveout (zuma-rmem.dtsi) is at G#9000_0000.
#[cfg(not(shim_handoff))]
pub const DISPLAY_FB: (usize, usize) = (0x8400_0000, 0x8600_0000);
#[cfg(shim_handoff)]
pub const DISPLAY_FB: (usize, usize) = (0, 0);

/// A cacheable heap for the display server (cold only): 32 MiB of Normal write-back, EL0 read/write, never executable DRAM above the framebuffers — a process heap outside its arc, so the 8 MiB arc pool doesn't have to carry it and the non-cacheable framebuffer region doesn't slow it (a typeface parse over non-cacheable memory ran for minutes, 2026-10-16). Its top 16 MiB is the display server's back buffer, where frames are composited before one write-only copy to the framebuffer. It ends where the camera's buffers begin (G#8800_0000). Granted as the region `display-heap`; nothing DMAs into it.
#[cfg(not(shim_handoff))]
pub const DISPLAY_HEAP: (usize, usize) = (0x8600_0000, 0x8800_0000);
#[cfg(shim_handoff)]
pub const DISPLAY_HEAP: (usize, usize) = (0, 0);

/// The display's temporal dither phases (cold only): 64 MiB of Normal non-cacheable, EL0 read/write memory for four 16 MiB frames the display server writes once per content change and the layer flips between every 100 ms (DISPLAY-CALIB.md, the present stage). Free DRAM on a cold boot: above the camera's diagnostic buffers (which end at G#8B10_0000) and below the first firmware carveout (G#9000_0000). Granted as the DMA region `display-phases`.
#[cfg(not(shim_handoff))]
pub const DISPLAY_PHASES: (usize, usize) = (0x8C00_0000, 0x9000_0000);
#[cfg(shim_handoff)]
pub const DISPLAY_PHASES: (usize, usize) = (0, 0);

/// The third range of the frame pool (cold only; frames.rs): 128 MiB of DRAM above the display's canvas (G#CA00_0000) and below the debug snapshot (G#D810_0000; the modem's carveouts are G#E800_0000 up), kernel-only 2 MiB blocks like the other ranges. The apps' four surfaces from 2026-10-27 (which replaced the single `app-surface` at G#C000_0000, over the modem image ABL loads there) until 2026-11-12, when surfaces became frames taken on demand (`SURF_VA`): ferros's own since then on either board, after jumps as well, as the two old pools are, so the pool after a jump keeps the memory the surfaces had.
#[cfg(not(shim_handoff))]
pub const POOL_SURF: (usize, usize) = (0xCA00_0000, 0xD200_0000);
#[cfg(shim_handoff)]
pub const POOL_SURF: (usize, usize) = (0, 0);
/// One surface's size: a whole panel at 64 bits a pixel and the porch before it, rounded up to a power of two so a masked process reaches it thru a handle (base and mask): the Pro's 1344 x 2992 is 30.7 MiB, the 8a's 1080 x 2400 is 19.8 MiB, so 32 MiB on both.
pub const SURFACE_SIZE: usize = 32 << 20;
/// The first 64 bytes of every surface are a porch nobody draws in (SANDBOX.md, "Handles"): a surface's handle spans its whole 32 MiB, and an access through it at the last offset reads up to its width less one byte past the end (63 for a structure load), into the next slot of the surfaces' window. With the porch that lands in the next surface's porch, never in its pixels. A process is told its surface 64 bytes in (SYS_DMA), so pixel 0 is at the porch's end for native pointers and handle offsets alike; a screen's pixels (1344 x 2992 x 8 bytes) fit the rest.
pub const SURFACE_PORCH: usize = 64;
/// How many surfaces may be given out at once (owner, 2026-11-12: Photon would not start, "no free surface (four are in use)", the attest screen holding two and Mahere backgrounded two): sixteen slots of the surfaces' window, each a full panel's 32 MiB of frames only while it is held, so the limit costs addresses, not memory (512 MiB with every slot held, from a pool of 5 to 9 GiB).
pub const SURFACE_SLOTS: usize = 16;
/// The surfaces' window (2026-11-12): `SURFACE_SLOTS` slots of `SURFACE_SIZE` addresses, slot k at `SURF_VA.0 + k * SURFACE_SIZE`, each mapping the 16 frames of the surface given out on it (process.rs `surface_take`), wherever in the pool they lie, Normal write-back, EL0 read/write, never executable, as the old carve-out was mapped; a slot never given out is unmapped, and a slot given back maps the blank frame (`surface_blank`) in every block, so a late read or text op of the display on a window whose owner just ended lands on nothing anyone owns rather than faulting.
/// Every surface lies back to back in one window of addresses as the four lay in DRAM until then, so every client keeps naming its surface by its address (`dma` past the porch) and the display finds surface k as before; only the frames behind the addresses moved, as an arc's do (ARCS.md).
/// G#A00_0000 into the GiB above the arcs' windows: each slot aligned to its 32 MiB (a handle's base must be), and the GPU's view of the surfaces (payloads/gpu: G#C000_0000 plus a surface's distance from G#CA00_0000, the old carve-out's base, which Mahere's build reckons from) starting on a GiB, G#50_0000_0000.
pub const SURF_VA: (usize, usize) = (0x50_0A00_0000, 0x50_0A00_0000 + SURFACE_SLOTS * SURFACE_SIZE);
/// The surfaces' window's level-2 table: one 2 MiB block entry per frame of a surface, invalid until the first surface is given out.
/// Also the mailboxes' two windows past the surfaces' (`MBOX_VA`, `MBOX_VIEW_VA`).
static mut L2_SURF: Table = Table([0; 512]);

/// The mailboxes (2026-11-19, docs/KERNEL.md "Mailboxes"; ferros_mailbox): each one frame of the pool, taken the first time its writer or a reader asks for it (process.rs `mbox_frame`) and kept for the boot, mapped twice.
/// The writers' window: mailbox k's frame at `MBOX_VA.0 + k * FRAME`, Normal write-back, EL0 read-write, never executable, as a surface's frame.
/// In the surfaces' GiB past its slots (which end at G#50_2A00_0000), on a 32 MiB boundary of its own: free addresses since the camera's window moved to a GiB of its own (2026-11-15).
pub const MBOX_VA: (usize, usize) = (0x50_3000_0000, 0x50_3000_0000 + MBOXES * MIB2);
/// The readers' window: the same frames at `MBOX_VIEW_VA.0 + k * FRAME`, Normal write-back, EL0 read-only (AP[2], which binds EL2 too in the VHE regime, as the camera's view: process.rs `dma_span` leaves the views out), never executable.
/// Read-only in the table itself, so no reader writes a mailbox thru its view, native or masked.
/// A masked reader reaches nothing but its capability's region; a native one could still name the writers' window by address, as it could any region in this one shared table (no per-process tables yet: pages_allowed_when_equivalent), and is trusted by its signature, as for every region.
pub const MBOX_VIEW_VA: (usize, usize) = (0x50_3200_0000, 0x50_3200_0000 + MBOXES * MIB2);
/// How many mailboxes there are (ferros_mailbox `NAMES`).
pub const MBOXES: usize = ferros_mailbox::NAMES.len();
const _: () = assert!(MBOX_VA.0 >= SURF_VA.1 && MBOX_VA.1 <= MBOX_VIEW_VA.0 && MBOX_VA.0 / GIB == SURF_VA.0 / GIB && (MBOX_VIEW_VA.1 - 1) / GIB == SURF_VA.0 / GIB && MBOX_VA.0 % MIB2 == 0 && MBOX_VIEW_VA.0 % MIB2 == 0 && ferros_mailbox::BYTES == MIB2, "the mailboxes' windows: past the surfaces' slots in their GiB, a frame a mailbox");

/// Mailbox k's frame at `pa` in both windows: read-write at the writer's, read-only at the readers'. Then `surface_unmapped` over both.
pub fn mbox_map(k: usize, pa: usize) {
    let t = unsafe { &mut (*(&raw mut L2_SURF)).0 };
    t[((MBOX_VA.0 + k * MIB2) / MIB2) % 512] = pool(vhe(), pa, BLOCK) | UXN;
    t[((MBOX_VIEW_VA.0 + k * MIB2) / MIB2) % 512] = pool(vhe(), pa, BLOCK) | UXN | AP_RO;
}

/// A square's place in the squares' window (`ferros_carve`): its class and which place of it.
pub type SquarePlace = ferros_carve::Place;

/// The squares' window (docs/PUCK-LAYERS.md; owner, 2026-12-29: "Need to make slots. fixed sizes is a no go"): one run of the arcs' address space where every puck's square lies in a place carved to the frames it holds, in place of sixteen slots of 64 MiB.
/// Its size is reckoned from this device's frame pool by ferros_carve's proof (under `4P * (log2(P) + 2)` frames of addresses, 624 GiB for husky's pool), rounded up to the power of two the windows' buddy gives, so no place is ever missing for a square whose frames the pool could give.
/// Every 2 MiB block of a place that was ever given maps a frame of its square's or the blank frame, as a slot's did: a read of a square that just ended or moved lands on nothing anyone owns.
struct Squares {
    base: usize,
    bytes: usize,
    carver: ferros_carve::Carver,
}
static mut SQUARES: Option<Squares> = None;

/// The window, made at its first use: None when the windows' space has no block that large (never on a 48-bit space that holds only arcs), said by the caller. Under the kernel lock.
fn squares() -> Option<&'static mut Squares> {
    let s = unsafe { &mut *(&raw mut SQUARES) };
    if s.is_none() {
        let carver = ferros_carve::Carver::new(crate::frames::total() as u64);
        let bytes = (carver.frames() as usize * MIB2).next_power_of_two();
        let base = crate::process::window_take(bytes)?;
        *s = Some(Squares { base, bytes, carver });
    }
    s.as_mut()
}

/// The squares' window as (base, bytes), None when it could not be made. Under the kernel lock.
pub fn squares_window() -> Option<(usize, usize)> {
    squares().map(|s| (s.base, s.bytes))
}

/// The first address of place `p`. Only after a `square_carve` answered, so the window is there.
pub fn square_va(p: SquarePlace) -> usize {
    let s = squares().unwrap();
    s.base + s.carver.at(p) as usize * MIB2
}

/// The frames of addresses place `p` has.
pub fn square_room(p: SquarePlace) -> usize {
    ferros_carve::Carver::room(p) as usize
}

/// Place `p` made ready: the tables its blocks walk thru, and every block of it the blank frame at `blank`. False when the pool has no frame for a table.
fn square_ready(p: SquarePlace, blank: usize) -> bool {
    let (va, len) = (square_va(p), square_room(p) * MIB2);
    if !tables_ready(va, va + len) {
        return false;
    }
    let mut a = va;
    while a < va + len {
        square_blank(a, blank);
        a += MIB2;
    }
    surface_unmapped(va, len);
    true
}

/// A place for a square that held no frame and now holds `frames` (at least one), every block of it the blank frame at `blank`, read-only, until the caller maps its frames (`square_map`). None when the window or a table for it could not be made: the frame pool's refusal, none of the carver's. Under the kernel lock.
pub fn square_carve(frames: usize, blank: usize) -> Option<SquarePlace> {
    let p = squares()?.carver.carve(frames as u64);
    if !square_ready(p, blank) {
        squares()?.carver.give(p);
        return None;
    }
    Some(p)
}

/// The place of the square at `p` once it holds `frames` (at least one): `p` itself, or a new place made ready as `square_carve`'s when it grew past `p` or shrank to a quarter of it; `p` is then the carver's again, its blocks left as they are for the caller to point at the blank frame (`square_blank`). None as `square_carve`, the square then still at `p`. Under the kernel lock.
pub fn square_resize(p: SquarePlace, frames: usize, blank: usize) -> Option<SquarePlace> {
    let q = squares()?.carver.resize(p, frames as u64);
    if q != p && !square_ready(q, blank) {
        square_back(Some(p), q);
        return None;
    }
    Some(q)
}

/// Place `p` back to the carver: its square holds no frame any more. Its blocks stay the blank frame. Under the kernel lock.
pub fn square_give(p: SquarePlace) {
    squares().unwrap().carver.give(p);
}

/// Point the squares' window's 2 MiB block at `va` (2 MiB aligned, inside a place made ready) at the frame at `pa`, mapped as a surface's frame is (Normal write-back, EL0 read/write, never executable). Call `surface_unmapped` over the blocks once they are written.
pub fn square_map(va: usize, pa: usize) {
    // A place made ready has its tables (`square_ready`): none here is a caller mapping outside its place, and fails loud.
    let l2 = slot_l2(va).unwrap();
    unsafe { (*(l2 as *mut [u64; 512]))[(va >> 21) & 511] = pool(vhe(), pa, BLOCK) | UXN };
}

/// The block at `va` the blank frame at `blank`, read-only: a read past a square's frames, or of a place its square left, reads zeros of nobody's, and a write there faults in the writer instead of landing in the one frame every such block shares.
pub fn square_blank(va: usize, blank: usize) {
    let l2 = slot_l2(va).unwrap();
    unsafe { (*(l2 as *mut [u64; 512]))[(va >> 21) & 511] = pool(vhe(), blank, BLOCK) | UXN | AP_RO };
}

/// A place's taking undone, for a caller that could not finish what it took it for: `new` back to the carver, and `old` (the place the square had, given back by `square_resize` when it moved) taken again. Under the kernel lock, with nothing carved between.
pub fn square_back(old: Option<SquarePlace>, new: SquarePlace) {
    if old == Some(new) {
        return;
    }
    let c = &mut squares().unwrap().carver;
    c.give(new);
    if let Some(p) = old {
        // The last place its class gave back is the next it gives.
        let again = c.carve(square_room(p) as u64);
        assert!(again == p, "a place given back and taken again at once is the same place");
    }
}

/// The camera's GiB (2026-11-15, owner: "full frame 1:1 ... integrating into the buffer"; docs/CAMERA.md "Modes, the bench and the slit"): the driver's window in its first half, the view in its second, one level-2 table of 2 MiB blocks, every one invalid until the driver asks.
/// Until then both lived in the surfaces' GiB past their slots (224 and 128 MiB), which a ring of 1:1 frames does not fit: the main's 8160 x 6144 RAW10 frame is 60 MiB (G#2800 a line), so its region with a ring of four is about 320 MiB, and the view of that ring 240 MiB.
const CAM_GIB: usize = 0x51_0000_0000;
static mut L2_CAM: Table = Table([0; 512]);

/// The camera driver's region (2026-11-14, docs/CAMERA.md "The driver"): each 2 MiB block one frame of the run of frames the driver holds (process.rs `cam_ask`), Normal non-cacheable, EL0 read/write, never executable, as the DMA regions are: the front end writes the frames by DMA and does not snoop the CPU's caches. Unmapped while nobody holds it.
/// 512 MiB of addresses since 2026-11-15 (the camera's GiB's first half; it was 128 MiB, then 224, in the surfaces' GiB). Addresses only; the frames are taken as the driver asks.
pub const CAM_VA: (usize, usize) = (CAM_GIB, CAM_GIB + (512 << 20));
const _: () = assert!(CAM_VA.0 % GIB == 0 && (CAM_VA.1 - 1) / GIB == CAM_VA.0 / GIB && CAM_VA.0 >= SURF_VA.0 + GIB && CAM_VA.1 <= GPUB_VA.0, "the camera's window: in a GiB of its own, between the surfaces' and the GPU blocks'");

/// The camera's window: the block at `va` maps frame `pa` (Normal non-cacheable, EL0 read/write, never executable), or nothing (`pa` None). Then `surface_unmapped` over what changed.
pub fn cam_map(va: usize, pa: Option<usize>) {
    let e = unsafe { &mut (*(&raw mut L2_CAM)).0[(va / MIB2) % 512] };
    *e = match pa {
        Some(pa) => dma_pool(vhe(), pa, BLOCK),
        None => 0,
    };
}

/// The camera's view (2026-11-15, the owner: "why the ridiculously low camera resolution?"; docs/CAMERA.md "The view"): the frames of the driver's image ring, read-only, for the kist that holds the camera, so it reads whole sensor frames in place where a reply carries at most 8 MiB (process.rs `REPLY_MAX`). The camera's GiB's second half: 512 MiB of addresses, a ring of eight 60 MiB 1:1 frames or of 256 frames of the pool. Each 2 MiB block one frame of the driver's run (process.rs `cam_view_give`), Normal non-cacheable as the driver's own window is (the front end writes them by DMA and does not snoop), EL0 read-only, never executable; the blank frame in every block once the view is taken back, so a reader still in a frame as it goes reads nothing anyone owns rather than faulting; unmapped before the first view.
pub const CAM_VIEW_VA: (usize, usize) = (CAM_VA.1, CAM_GIB + GIB);
const _: () = assert!(CAM_VIEW_VA.0 == CAM_VA.1 && (CAM_VIEW_VA.1 - 1) / GIB == CAM_VA.0 / GIB && CAM_VIEW_VA.0 % MIB2 == 0, "the camera's view: in the camera's GiB, past the driver's window");

/// The camera's view: the block at `va` maps frame `pa`, Normal non-cacheable, EL0 read-only (AP[2], which binds EL2 too in the VHE regime, so the kernel never writes thru it either: process.rs `dma_span` leaves the view out), never executable. Then `surface_unmapped` over what changed.
/// With `cached` (2026-11-18, docs/CAMERA.md "A cacheable view") Normal write-back inner shareable instead, the same rights: the front end still does not snoop, so the driver has each buffer's lines cleaned and invalidated as it hands the buffer to the holder (process.rs `cam_lines`), and nothing the cores kept or fetched while the front end wrote it is read.
/// Every alias of these frames is then cacheable or non-cacheable by role: the kernel's own (write-back, `frame_block`), the driver's window (non-cacheable, `cam_map`) and this one; the lines a write-back reader brings in are clean (nobody writes thru a write-back alias of a camera frame after the region's take cleaned it), so dropping them loses nothing.
pub fn cam_view_map(va: usize, pa: usize, cached: bool) {
    let e = unsafe { &mut (*(&raw mut L2_CAM)).0[(va / MIB2) % 512] };
    *e = if cached { pool(vhe(), pa, BLOCK) | UXN | AP_RO } else { dma_pool(vhe(), pa, BLOCK) | AP_RO };
}

/// The most GPU memory one client may hold (2026-11-13, the coordinator's call, the owner may resize it: a power of two of at least a frame): its block, frames of the pool on demand (process.rs `block_grow`). Mahere at the 8a's 1080 x 2400 names up to 376 cells of a MiB at full detail, which 384 MiB would not quite hold beside its frame regions; 512 MiB did.
/// A GiB since 2026-12-23 (owner, to Mahere's session: "I'd go for more memory. the fps is quite slow when it's high rez"): on komodo's 1344 x 2992 Mahere filled all 445 cell slots of 512 MiB, forgot 67 cells with their slots and read them again from the vault.
pub const GPU_BLOCK_MOST: usize = 1 << 30;
/// How many GPU blocks may be held at once: slots of the blocks' window, each `GPU_BLOCK_MOST` of addresses and as many frames as its holder asked for, so the limit costs addresses, not memory.
pub const GPU_BLOCK_SLOTS: usize = 16;
/// The GPU blocks' window (2026-11-13, replacing the fixed 128 MiB layer arena at G#9800_0000, which joined the frame pool): `GPU_BLOCK_SLOTS` slots of `GPU_BLOCK_MOST` addresses, slot k at `GPUB_VA.0 + k * GPU_BLOCK_MOST`, each mapping the frames of the block given out on it from its start (process.rs `block_grow`), wherever in the pool they lie, Normal write-back, EL0 read/write, never executable, as the arena was mapped.
/// A block grows in place (its slot's addresses are reserved whole), so a client's pointers and the offsets it names to its kernels from `ferros_sys::gpu::ARENA_VA` never change; each slot is aligned to `GPU_BLOCK_MOST`, so a block of any power of two at its start is aligned to its size, as a handle's base must be.
/// A slot never given out is unmapped; a block given back maps the blank frame (process.rs `blank_frame`) in every entry it had, so a thread of its owner still running elsewhere as it ends writes nothing anyone owns.
/// Sixteen GiBs from G#58_0000_0000 to G#5C_0000_0000: above the surfaces' window, below the shares' at G#60_0000_0000, inside the 39-bit space TTBR0 walks.
pub const GPUB_VA: (usize, usize) = (0x58_0000_0000, 0x58_0000_0000 + GPU_BLOCK_SLOTS * GPU_BLOCK_MOST);
/// The blocks' window's GiBs, each its level-2 table: one 2 MiB block entry per frame of a block, invalid until a block is given out there.
const GPUB_GIBS: usize = (GPU_BLOCK_SLOTS * GPU_BLOCK_MOST).div_ceil(GIB);
static mut L2_GPUB: [Table; GPUB_GIBS] = [const { Table([0; 512]) }; GPUB_GIBS];
const _: () = assert!(GPU_BLOCK_MOST.is_power_of_two() && GPU_BLOCK_MOST >= MIB2 && GPUB_VA.0 % GPU_BLOCK_MOST == 0 && GPUB_VA.0 % GIB == 0 && GPUB_VA.1 <= 0x80_0000_0000, "the blocks' window: slots aligned to their size, inside the 39-bit space");

/// The display's sprite cache (cold only): 32 MiB of Normal write-back, EL0 read/write, never executable memory in the same GiB, 32 MiB clear of the apps' surface (in case the bootloader's modem image runs past it): every circle's drawn pixels, kept while its size and turn stay, so a pan blits rather than redraws. A screen packed with circles needs ~20 MB of square sprites; the 6 MiB the display's heap could spare thrashed at 200 circles (2026-10-24: every icon redrawn every frame, 11 ms). Free per the device tree (the first carveout in this GiB is G#E800_0000). Granted as the region `display-sprites`.
#[cfg(not(shim_handoff))]
pub const DISPLAY_SPRITES: (usize, usize) = (0xC400_0000, 0xC800_0000);
#[cfg(shim_handoff)]
pub const DISPLAY_SPRITES: (usize, usize) = (0, 0);

/// The display's canvas (cold only): 32 MiB of Normal write-back, EL0 read/write, never executable memory right above the sprites — the back buffer where frames are composited, 16 bits a channel (a WQHD frame of 64-bit pixels is 30.7 MiB; the 8-bit canvas lived in the top half of the display heap). Granted as the region `display-canvas`. 2026-10-24: the sprite region doubled with it to 64 MiB (sprites are 64-bit pixels too).
#[cfg(not(shim_handoff))]
pub const DISPLAY_CANVAS: (usize, usize) = (0xC800_0000, 0xCA00_0000);
#[cfg(shim_handoff)]
pub const DISPLAY_CANVAS: (usize, usize) = (0, 0);

/// HCR_EL2 / CPTR_EL2 as the loader left them, restored before RELOAD hands over.
static mut BOOT_HCR: u64 = 0;
static mut BOOT_CPTR: u64 = 0;
static mut VHE: bool = false;
const HCR_TGE: u64 = 1 << 27;
const HCR_E2H: u64 = 1 << 34;

const GIB: usize = 1 << 30;
/// TCR's T0SZ: 64 less the VA's bits (48 since docs/NO-CEILINGS.md step 2).
const T0SZ: u64 = 16;
const MIB2: usize = 1 << 21;
const PAGE: usize = 1 << 12;

// MAIR_EL2: Attr0 Device-nGnRnE (G#00), Attr1 Normal write-back read/write-allocate (G#FF), Attr2 Normal non-cacheable (G#44).
const MAIR: u64 = 0x00 | (0xFF << 8) | (0x44 << 16);
const ATTR_DEVICE: u64 = 0 << 2;
const ATTR_NORMAL: u64 = 1 << 2;
const ATTR_NC: u64 = 2 << 2;
// Descriptor bits. Non-VHE EL2 regime: AP[1] (bit 6) is RES1, one XN (bit 54). VHE (EL2&0 regime): AP[1] = EL0 access, UXN (bit 54) / PXN (bit 53). SH inner shareable (bits 9:8), AF (bit 10).
const AP_EL2: u64 = 1 << 6;
const AP_EL0: u64 = 1 << 6;
/// AP[2]: read-only (for either EL in the VHE regime).
const AP_RO: u64 = 1 << 7;
const SH_INNER: u64 = 3 << 8;
const AF: u64 = 1 << 10;
const XN: u64 = 1 << 54;
const UXN: u64 = 1 << 54;
const PXN: u64 = 1 << 53;
const BLOCK: u64 = 0b01;
const TABLE_OR_PAGE: u64 = 0b11;

fn device(vhe: bool, addr: usize, kind: u64) -> u64 {
    addr as u64 | kind | ATTR_DEVICE | AF | if vhe { UXN | PXN } else { AP_EL2 | XN }
}
/// Device memory EL0 may read and write (VHE), never executable: the modem's shared memory (`MODEM_WINDOWS`).
fn device_el0(vhe: bool, addr: usize, kind: u64) -> u64 {
    addr as u64 | kind | ATTR_DEVICE | AF | if vhe { AP_EL0 | UXN | PXN } else { AP_EL2 | XN }
}
fn normal(vhe: bool, addr: usize, kind: u64) -> u64 {
    addr as u64 | kind | ATTR_NORMAL | SH_INNER | AF | if vhe { UXN } else { AP_EL2 }
}
fn pool(vhe: bool, addr: usize, kind: u64) -> u64 {
    if vhe { addr as u64 | kind | ATTR_NORMAL | SH_INNER | AF | AP_EL0 | PXN } else { normal(false, addr, kind) }
}
fn dma_pool(vhe: bool, addr: usize, kind: u64) -> u64 {
    addr as u64 | kind | ATTR_NC | SH_INNER | AF | if vhe { AP_EL0 | UXN | PXN } else { AP_EL2 | XN }
}
/// A pool page (VHE EL0): Normal cacheable, EL0-accessible, never executable at EL2 (PXN). `writable` clears AP[2]; `exec` clears UXN so EL0 may execute it. Default (the state a freed/fresh arc page is left in) is writable, non-executable — data.
fn pool_page(vhe: bool, addr: usize, writable: bool, exec: bool) -> u64 {
    if !vhe {
        return normal(false, addr, TABLE_OR_PAGE);
    }
    let mut d = addr as u64 | TABLE_OR_PAGE | ATTR_NORMAL | SH_INNER | AF | AP_EL0 | PXN;
    if !writable {
        d |= AP_RO;
    }
    if !exec {
        d |= UXN;
    }
    d
}
fn uncached(vhe: bool, addr: usize, kind: u64) -> u64 {
    addr as u64 | kind | ATTR_NC | SH_INNER | AF | if vhe { UXN | PXN } else { AP_EL2 | XN }
}
/// A frame of the pool at its own address (frames.rs): Normal write-back, the kernel's alone (no EL0 access), never executable.
fn frame_block(vhe: bool, addr: usize) -> u64 {
    addr as u64 | BLOCK | ATTR_NORMAL | SH_INNER | AF | if vhe { UXN | PXN } else { AP_EL2 | XN }
}
/// Whether the 2 MiB block at `a` is a frame of the pool.
fn in_frames(a: usize) -> bool {
    crate::frames::map().iter().any(|&(lo, hi)| a >= lo && a + MIB2 <= hi)
}
/// A page the kernel may read and write and no process may touch: an arc's guard, the page under its first stack, the slack of its last frame past its size.
fn kernel_page(addr: usize) -> u64 {
    addr as u64 | TABLE_OR_PAGE | ATTR_NORMAL | SH_INNER | AF | PXN | UXN
}
/// The output address bits of a descriptor (47:12).
const OA: u64 = 0x0000_FFFF_FFFF_F000;

/// Whether the cores implement VHE (ID_AA64MMFR1_EL1.VH, bits 11:8).
fn has_vhe() -> bool {
    let v: u64;
    unsafe { asm!("mrs {}, ID_AA64MMFR1_EL1", out(reg) v) };
    (v >> 8) & 0xF != 0
}

/// Whether ferros switched to VHE (processes can run at EL0).
pub fn vhe() -> bool {
    unsafe { VHE }
}

fn dma_range() -> (usize, usize) {
    unsafe { (&raw const __dma_start as usize, &raw const __dma_end as usize) }
}

/// Build the table and turn the MMU and data cache on. Call once, first thing in kernel_main (after the killswitch). Returns false (and changes nothing) if the layout doesn't fit.
pub fn enable() -> bool {
    let (w0, w1) = WINDOW;
    let (d0, d1) = dma_range();
    let (p0, p1) = POOL;
    let (q0, q1) = DMA_POOL;
    let (f0, f1) = DISPLAY_FB;
    let (h0, h1) = DISPLAY_HEAP;
    let (t0, t1) = DISPLAY_PHASES;
    let dma_ok = q0 == q1 || (q0 % MIB2 == 0 && q1 % MIB2 == 0 && q0 >= w0 && q1 <= w1 && (q1 <= p0 || q0 >= p1) && (q1 <= d0 || q0 >= d1));
    // The framebuffers and the display heap sit outside the window but in its GiB (so the level-2 table covers them), 2 MiB aligned, apart from each other.
    let outside = |a: usize, b: usize| a == b || (a % MIB2 == 0 && b % MIB2 == 0 && a / GIB == w0 / GIB && (b - 1) / GIB == w0 / GIB && (b <= w0 || a >= w1));
    let fb_ok = outside(f0, f1) && outside(h0, h1) && (f1 <= h0 || h1 <= f0 || f0 == f1 || h0 == h1) && outside(t0, t1) && (t0 == t1 || (t0 >= f1.max(h1)));
    if w0 / GIB != (w1 - 1) / GIB || d0 < w0 || d1 > w1 || (d1 - 1) / MIB2 - d0 / MIB2 >= 2 || p0 < w0 || p1 > w1 || (d0 < p1 && p0 < d1) || !dma_ok || !fb_ok {
        return false;
    }
    let vhe = has_vhe();
    unsafe {
        let l1 = &mut *(&raw mut L1);
        let l2 = &mut *(&raw mut L2);
        let l3 = &mut *(&raw mut L3);
        for (i, e) in l1.0.iter_mut().enumerate() {
            *e = device(vhe, i * GIB, BLOCK);
        }
        // The first GiB at 2 MiB granularity, so the USB controller's block can be EL0's and every other MMIO block stays the kernel's.
        let l2lo = &mut *(&raw mut L2_LO);
        for (j, e) in l2lo.0.iter_mut().enumerate() {
            let a = j * MIB2;
            *e = if (a >= USB_REGS.0 && a + MIB2 <= USB_REGS.1) || (a >= GPU_REGS.0 && a + MIB2 <= GPU_REGS.1) { device_el0(vhe, a, BLOCK) } else { device(vhe, a, BLOCK) };
        }
        l1.0[0] = &raw const L2_LO as u64 | TABLE_OR_PAGE;
        let gib = w0 / GIB * GIB;
        l1.0[w0 / GIB] = &raw const L2 as u64 | TABLE_OR_PAGE;
        let mut next_l3 = 0;
        for (j, e) in l2.0.iter_mut().enumerate() {
            let a = gib + j * MIB2;
            *e = if (f0 != f1 && a >= f0 && a + MIB2 <= f1) || (t0 != t1 && a >= t0 && a + MIB2 <= t1) || (USB_DMA.0 != USB_DMA.1 && a >= USB_DMA.0 && a + MIB2 <= USB_DMA.0 + USB_DMA_NC) || (GPU_MEM.0 != GPU_MEM.1 && a >= GPU_MEM.0 && a + MIB2 <= GPU_SNOOP) {
                dma_pool(vhe, a, BLOCK)
            } else if (a >= AOC_IPC.0 && a + MIB2 <= AOC_IPC.1) || (a >= AOC_PLAY_LO.0 && a + MIB2 <= AOC_PLAY_LO.1) || (a >= AOC_PLAY_HI.0 && a + MIB2 <= AOC_PLAY_HI.1) || (a <= AOC_CAPTURE.0 && AOC_CAPTURE.1 <= a + MIB2) {
                // The capture window is 1 MiB inside one 2 MiB block: the block is mapped EL0, and the grant (its handle) reaches only the window.
                device_el0(vhe, a, BLOCK)
            } else if (h0 != h1 && a >= h0 && a + MIB2 <= h1) || (USB_DMA.0 != USB_DMA.1 && a >= USB_DMA.0 + USB_DMA_NC && a + MIB2 <= USB_DMA.1) || (GPU_MEM.0 != GPU_MEM.1 && a == GPU_SNOOP) {
                pool(vhe, a, BLOCK) | UXN
            } else if in_frames(a) {
                // A frame of the pool (the page pool's and the big pool's ranges until 2026-11-11): the kernel's, by its own address; a process reaches it only through its window.
                frame_block(vhe, a)
            } else if a + MIB2 <= w0 || a >= w1 {
                device(vhe, a, BLOCK)
            } else if a >= q0 && a + MIB2 <= q1 {
                dma_pool(vhe, a, BLOCK)
            } else if a + MIB2 > d0 && a < d1 {
                let t = &mut l3[next_l3];
                // The UFS run bounce alone of the DMA pages is cacheable (process.rs `UFS_RUN`: each command keeps its cache upkeep, and the copy out of it runs at cache speed).
                let (r0, r1) = crate::process::ufs_run_range();
                for (k, p) in t.0.iter_mut().enumerate() {
                    let pa = a + k * PAGE;
                    *p = if pa >= d0 && pa < d1 && !(pa >= r0 && pa < r1) { uncached(vhe, pa, TABLE_OR_PAGE) } else { normal(vhe, pa, TABLE_OR_PAGE) };
                }
                let d = &raw const t.0 as u64 | TABLE_OR_PAGE;
                next_l3 += 1;
                d
            } else {
                normal(vhe, a, BLOCK)
            };
        }
        // The GiB above: Device blocks as before (the ramoops block, ABL's splash, the carveouts all live there), the display's sprites and canvas Normal, the frames of the pool's third range (POOL_SURF) the kernel's.
        let (p0, p1) = DISPLAY_SPRITES;
        let (q0, q1) = DISPLAY_CANVAS;
        if p0 != p1 && p0 / GIB == w0 / GIB + 1 {
            let l2h = &mut *(&raw mut L2_HI);
            let base = p0 / GIB * GIB;
            for (j, e) in l2h.0.iter_mut().enumerate() {
                let a = base + j * MIB2;
                let normal_here = (a >= p0 && a + MIB2 <= p1) || (q0 != q1 && a >= q0 && a + MIB2 <= q1);
                let modem_here = MODEM_WINDOWS.iter().any(|w| a >= w.0 && a + MIB2 <= w.1);
                *e = if normal_here {
                    pool(vhe, a, BLOCK) | UXN
                } else if in_frames(a) {
                    frame_block(vhe, a)
                } else if modem_here && a == MODEM_TX_NC.0 & !(MIB2 - 1) {
                    let t = &mut *(&raw mut L3_MODEM);
                    for (k, p) in t.0.iter_mut().enumerate() {
                        let pa = a + k * PAGE;
                        *p = if pa >= MODEM_TX_NC.0 && pa < MODEM_TX_NC.1 { dma_pool(vhe, pa, TABLE_OR_PAGE) } else { device_el0(vhe, pa, TABLE_OR_PAGE) };
                    }
                    &raw const t.0 as u64 | TABLE_OR_PAGE
                } else if modem_here {
                    device_el0(vhe, a, BLOCK)
                } else {
                    device(vhe, a, BLOCK)
                };
            }
            l1.0[p0 / GIB] = &raw const L2_HI as u64 | TABLE_OR_PAGE;
        }
        // The high bank's GiBs that hold frames (frames.rs: husky's 9 GiB from G#8_8000_0000): the frames Normal and the kernel's, every other block Device as the GiB was.
        let l2d = &mut *(&raw mut L2_DRAM);
        for (g, t) in l2d.iter_mut().enumerate() {
            let base = (DRAM_GIB0 + g) * GIB;
            if !crate::frames::map().iter().any(|&(lo, hi)| lo < base + GIB && hi > base) {
                continue;
            }
            for (j, e) in t.0.iter_mut().enumerate() {
                let a = base + j * MIB2;
                *e = if in_frames(a) { frame_block(vhe, a) } else { device(vhe, a, BLOCK) };
            }
            l1.0[DRAM_GIB0 + g] = &raw const t.0 as u64 | TABLE_OR_PAGE;
        }
        // Level 0: the first 512 GiB are `L1`; the arcs' windows above are invalid until an arc maps a frame there (`tables_ready`).
        (*(&raw mut L0)).0[0] = &raw const L1 as u64 | TABLE_OR_PAGE;
        // The surfaces' window: its level-2 table in place, every block invalid until the first surface is given out (`surface_map`).
        l1.0[SURF_VA.0 / GIB] = &raw const L2_SURF as u64 | TABLE_OR_PAGE;
        // The GiB the pucks' sixteen slots had until 2026-12-29 (G#50_4000_0000): nothing lives there now, and nothing is mapped there; the squares lie in a window of the arcs' space (`squares`).
        l1.0[0x50_4000_0000 / GIB] = 0;
        // The camera's GiB: its level-2 table in place, every block invalid until the driver asks for its region (`cam_map`).
        l1.0[CAM_GIB / GIB] = &raw const L2_CAM as u64 | TABLE_OR_PAGE;
        // The GPU blocks' window: its GiBs' level-2 tables in place, every block invalid until a block is given out there (`gpub_map`).
        for (g, t) in (*(&raw const L2_GPUB)).iter().enumerate() {
            l1.0[GPUB_VA.0 / GIB + g] = &raw const t.0 as u64 | TABLE_OR_PAGE;
        }
        // The tables went to DRAM with the MMU off. Discard any stale lines over the window (left by the loader; ours bypassed the cache) before the window becomes cacheable — including the table walker's view of the tables. Not the heap's second region (cold): it is discarded later, off the boot path, before the heap takes it (`heap2_prepare`; its 26 MiB of lines cost the boot ~235 ms here, 2026-10-26).
        asm!("dsb sy");
        let mut a = w0;
        #[cfg(not(shim_handoff))]
        let w1 = HEAP2.0;
        while a < w1 {
            asm!("dc ivac, {}", in(reg) a);
            a += 64;
        }
        // Record the boot HCR/CPTR, then (VHE) switch E2H + TGE with FP/SIMD explicitly untrapped (CPTR_EL2 in CPACR form: FPEN bits 21:20 = 0b11).
        let hcr: u64;
        let cptr: u64;
        asm!("mrs {}, hcr_el2", "mrs {}, cptr_el2", out(reg) hcr, out(reg) cptr);
        BOOT_HCR = hcr;
        BOOT_CPTR = cptr;
        if vhe {
            asm!(
                "msr hcr_el2, {h}",
                "isb",
                "msr cptr_el2, {c}",
                "isb",
                h = in(reg) hcr | HCR_E2H | HCR_TGE,
                c = in(reg) 3u64 << 20,
            );
            VHE = true;
            // EL0 may read the counters (CNTHCTL_EL2 in its E2H layout: EL0PCTEN b0, EL0VCTEN b1), so processes can time their own delays.
            asm!("mrs {t}, cnthctl_el2", "orr {t}, {t}, #3", "msr cnthctl_el2, {t}", "isb", t = out(reg) _);
            crate::pmu::el0_on();
        }
        // TCR_EL2. Non-VHE: T0SZ 16 (48-bit VA, the walk from level 0; T0SZ 25 and 39 bits until docs/NO-CEILINGS.md step 2), inner/outer write-back walks, inner shareable, 4 KiB granule, 40-bit PA, RES1 bits 23 and 31. VHE (TCR_EL1 layout): the same for TTBR0, TTBR1 walks disabled (EPD1, TG1 = 4 KiB), IPS 40-bit.
        let tcr: u64 = if vhe {
            T0SZ | (1 << 8) | (1 << 10) | (3 << 12) | (25 << 16) | (1 << 23) | (2 << 30) | (2 << 32)
        } else {
            T0SZ | (1 << 8) | (1 << 10) | (3 << 12) | (2 << 16) | (1 << 23) | (1 << 31)
        };
        asm!(
            "dsb sy",
            "msr mair_el2, {mair}",
            "msr tcr_el2, {tcr}",
            "msr ttbr0_el2, {ttbr}",
            "isb",
            "tlbi alle2",
            "dsb sy",
            "isb",
            "mrs {t}, sctlr_el2",
            "orr {t}, {t}, #(1 << 0)",
            "orr {t}, {t}, #(1 << 2)",
            "orr {t}, {t}, #(1 << 12)",
            // VHE meanings (RES1/RES0 otherwise): SPAN (23) = 1 so taking an exception never sets PAN (the kernel reads arcs); UMA (9) = 0 so EL0 cannot mask interrupts (the killswitch); UCI (26), DZE (14), UCT (15) = 0.
            "orr {t}, {t}, #(1 << 23)",
            "bic {t}, {t}, #(1 << 9)",
            "bic {t}, {t}, #(1 << 26)",
            "bic {t}, {t}, #(1 << 14)",
            "bic {t}, {t}, #(1 << 15)",
            // Pointer authentication off for EL2 and EL0 whatever the boot path left (EnIA 31, EnIB 30, EnDA 27, EnDB 13): the four keys hold shares of the ira and wairua (keys.rs), and C built with branch protection carries PACIASP/AUTIASP, which would sign return addresses with them and hand an app a keyed value of a share.
            // Measured clear on the Pro 2026-11-14 (SCTLR_EL2 G#30C51995 on boot b870), but inherited from the loader until now; the workers copy this register (smp.rs, x3.rs).
            "bic {t}, {t}, #(1 << 31)",
            "bic {t}, {t}, #(1 << 30)",
            "bic {t}, {t}, #(1 << 27)",
            "bic {t}, {t}, #(1 << 13)",
            "msr sctlr_el2, {t}",
            "isb",
            mair = in(reg) MAIR,
            tcr = in(reg) tcr,
            ttbr = in(reg) &raw const L0 as u64,
            t = out(reg) _,
        );
        // BTI for EL0 (SCTLR_EL2.BT0 under VHE): enforced only on guarded pages, which only BTI capsules' code gets (set_arc_wx), so nothing else changes.
        if vhe {
            asm!("mrs {t}, sctlr_el2", "orr {t}, {t}, #(1 << 35)", "msr sctlr_el2, {t}", "isb", t = out(reg) _);
        }
    }
    true
}

/// Whether the MMU is on (SCTLR_EL2.M).
pub fn is_on() -> bool {
    let s: u64;
    unsafe { asm!("mrs {}, sctlr_el2", out(reg) s) };
    s & 1 != 0
}

/// Before RELOAD's copy stub: write every dirty line in the window back to DRAM and drop it, then turn the MMU and caches off, so the stub copies the staged image with the MMU off (as the next image expects) and no stale line can later be written back over it. IRQs must already be masked.
pub fn off_for_handover() {
    if !is_on() {
        return;
    }
    // The kernel's kept copy opened again: the walk below cleans and drops every line of the window, the copy's among them, and the hand-over's last words go into its record.
    #[cfg(not(shim_handoff))]
    if crate::restart::kept() != 0 {
        seal(HEAP2.0, HEAP2.0 + crate::restart::kept(), false);
    }
    let (w0, w1) = WINDOW;
    unsafe {
        asm!("dsb sy");
        let mut a = w0;
        while a < w1 {
            asm!("dc civac, {}", in(reg) a);
            a += 64;
        }
        asm!(
            "dsb sy",
            "mrs {t}, sctlr_el2",
            "bic {t}, {t}, #(1 << 0)",
            "bic {t}, {t}, #(1 << 2)",
            "msr sctlr_el2, {t}",
            "isb",
            "tlbi alle2",
            "ic ialluis",
            "dsb sy",
            "isb",
            // Back to the loader's register layout (non-VHE), as the next image expects.
            "msr hcr_el2, {h}",
            "isb",
            "msr cptr_el2, {c}",
            "isb",
            t = out(reg) _,
            h = in(reg) BOOT_HCR,
            c = in(reg) BOOT_CPTR,
        );
        VHE = false;
    }
}

/// Set the W^X attributes of an arc's pages (SANDBOX.md), then invalidate the TLB for them. A masked process marks `[exec_start, exec_end)` read-only + executable (its checked `.text`) and leaves every other page writable + non-executable (grants, read-only data, input, stack). A native dev process (`native`) gets the whole arc RWX. Call after writing the code, before entering. Each page keeps the frame it maps; a freed arc's frames go back with fresh tables (frames.rs `give`), so nothing resets them here.
pub fn set_arc_wx(base: usize, size: usize, exec_start: usize, exec_end: usize, native: bool, guarded: bool) {
    if !vhe() {
        return;
    }
    if page_entry(base).is_none() || page_entry(base + size - PAGE).is_none() {
        return;
    }
    unsafe {
        // A slot's level-3 table looked up once for its 512 pages (`page_entry` per page walked the level 2 entry for each).
        let mut a = base;
        while a < base + size {
            let t = &mut *(slot_table(a).unwrap() as *mut [u64; 512]);
            let end = (a & !(MIB2 - 1)) + MIB2;
            while a < base + size && a < end {
                let exec = native || (a >= exec_start && a < exec_end);
                let writable = native || !exec;
                let e = &mut t[(a / PAGE) % 512];
                // A BTI capsule's code on guarded pages (GP, bit 50): every indirect branch into them must land on a `bti` instruction (SCTLR_EL2.BT0, set at boot), so no jump enters a multi-instruction check midway.
                *e = pool_page(true, (*e & OA) as usize, writable, exec) | if guarded && exec && !native { 1 << 50 } else { 0 };
                a += PAGE;
            }
        }
    }
    // Every core's TLB told, as `unmapped` tells it: page by page up to 8 MiB, past that the whole TLB at once.
    // Why (the Pro, 2026-11-22, b1129): one broadcast invalidation a page is about 70 ns, and with the PTE writes it held the kernel lock 60 to 64 ms in `build_from` for a dev run's 3 GiB native arc (786,432 pages), against 4.5 ms for the stored Lumis's 28 MiB (`diag log`: the build of a kist's launch).
    unmapped(base, size);
}

/// The end of every broadcast TLB invalidation: the DSB that waits for every core, then the invalidation and its DSB once more, then the ISB.
/// WHY the repeat: Cortex-A510 erratum 2441009 (r0p0 to r1p1; husky's are r1p1, CPU-FEATURES.md): a TLBI and DSB can complete while an access on an A510 that uses the old translation is still in flight. Repeating the TLBI and DSB waits that access out (the erratum's workaround, as Linux's ARM64_WORKAROUND_REPEAT_TLBI). With the A510s running processes (smp.rs), a frame unmapped and then handed on could otherwise still be read or written by one of them.
#[inline(always)]
fn tlbi_done() {
    unsafe { asm!("dsb ish", "tlbi vae1is, xzr", "dsb ish", "isb") };
}

/// CTR_EL0 as every core that has run ferros reads it, ANDed (each worker adds its own at its start, smp.rs `ferros_core_main`): IDC and DIC (bits 28, 29) set only when every core has them, as Linux sanitises the register across a big.LITTLE system. `sync_exec` skips the clean or the invalidation only on that.
pub static CTR_ALL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(u64::MAX);
/// This core's CTR_EL0 into `CTR_ALL`.
pub fn ctr_note() -> u64 {
    let ctr: u64;
    unsafe { asm!("mrs {}, ctr_el0", out(reg) ctr) };
    CTR_ALL.fetch_and(ctr, core::sync::atomic::Ordering::AcqRel) & ctr
}

/// Make freshly written code at [addr, addr + len) executable: clean it to the point of unification unless every core's data cache is coherent there already (CTR_EL0.IDC, as `sync_exec`), then invalidate the I-cache.
/// Why the skip (2026-11-22): `build_from` runs this under the kernel lock, one `dc cvau` a line, 360,000 of them for Lumis's 23 MB of code; the Pro reads IDC on every core (`CTR_ALL` G#9444_C004, KERNEL.md), so the clean did nothing there.
pub fn sync_code(addr: usize, len: usize) {
    let ctr = ctr_note();
    unsafe {
        if ctr & (1 << 28) == 0 {
            let mut a = addr & !63;
            while a < addr + len {
                asm!("dc cvau, {}", in(reg) a);
                a += 64;
            }
        }
        asm!("dsb ish", "ic ialluis", "dsb ish", "isb");
    }
}

/// The grants page (SANDBOX.md, "Handles"): the arc's first 4 KiB, the handle table, the tokens, the preferences and the ihi. Read-only to everyone once the kernel has written it (the map has no "kernel writes, the process does not": a page is read-only at every level or at none), so a process cannot forge a handle; the kernel opens it to write a preference and closes it again. Non-executable always.
pub fn grants_page(base: usize, writable: bool) {
    if !vhe() {
        return;
    }
    let a = base;
    let Some(e) = page_entry(a) else { return };
    unsafe {
        *e = pool_page(true, (*e & OA) as usize, writable, false);
        asm!("dsb ish");
        asm!("tlbi vae1is, {x}", x = in(reg) (a as u64) >> 12);
        tlbi_done();
    }
}

/// `len` bytes of an arc from `base` made kernel-only: the page under its first thread's stack (process.rs STACK_GUARD), so a stack run past its end faults with the process named. The kernel keeps its own access: a syscall buffer may name it, and the kernel's write there must not fault.
pub fn guard_pages(base: usize, len: usize) {
    if !vhe() {
        return;
    }
    unsafe {
        let mut a = base;
        while a < base + len {
            if let Some(e) = page_entry(a) {
                *e = kernel_page((*e & OA) as usize);
            }
            a += PAGE;
        }
        asm!("dsb ish");
        let mut a = base;
        while a < base + len {
            asm!("tlbi vae1is, {x}", x = in(reg) (a as u64) >> 12);
            a += PAGE;
        }
        tlbi_done();
    }
}

/// `len` bytes of an arc from `va` handed to the process as data (`open`: writable, never executable) or taken back to kernel-only, each page keeping its frame: the pages of a masked arc's last frame between its old size and its new one (process.rs `arc_resize`).
pub fn pages_open(va: usize, len: usize, open: bool) {
    if !vhe() {
        return;
    }
    let mut a = va;
    while a < va + len {
        if let Some(e) = page_entry(a) {
            let pa = (*e & OA) as usize;
            *e = if open { pool_page(true, pa, true, false) } else { kernel_page(pa) };
        }
        a += PAGE;
    }
    unmapped(va, len);
}

/// One page of an arc taken to kernel-only (SYS_ARC `ARC_GUARD`, process.rs `arc_call`): the guard under a thread's stack. Only a page the process may write closes (a native arc's spawn-time pages are writable and executable, grown ones writable only, `set_arc_wx`); the page's own permission bits come back for `page_unguard`. Every core forgets the old entry. None, with nothing changed, for any other page or one not mapped.
pub fn page_guard(va: usize) -> Option<u64> {
    if !vhe() {
        return None;
    }
    let e = page_entry(va)?;
    if *e & 1 == 0 || *e & AP_EL0 == 0 || *e & AP_RO != 0 {
        return None;
    }
    let attrs = *e & !OA;
    *e = kernel_page((*e & OA) as usize);
    unmapped(va, PAGE);
    Some(attrs)
}

/// A guard page handed back with the permission bits `page_guard` took from it (SYS_ARC `ARC_UNGUARD`), on whatever frame the page lies in now (a move keeps the page kernel-only, `retable`). False, with nothing changed, unless the page is kernel-only now.
pub fn page_unguard(va: usize, attrs: u64) -> bool {
    if !vhe() {
        return false;
    }
    let Some(e) = page_entry(va) else { return false };
    let pa = (*e & OA) as usize;
    if *e != kernel_page(pa) {
        return false;
    }
    *e = attrs | pa as u64;
    unmapped(va, PAGE);
    true
}

/// Map frame `pa` at the window slot `va` (2 MiB aligned, inside ARC_VA) through the frame's own level-3 table at `table` (frames.rs): its first `usable` bytes as the process's data (writable, never executable; `set_arc_wx` makes code of them), the rest kernel-only (the slack of an arc smaller than its frames, which is a masked arc's guard). The slot must be unmapped. Call `mapped` once the arc's slots are in.
pub fn map_slot(va: usize, pa: usize, table: usize, usable: usize) {
    let t = unsafe { &mut *(table as *mut [u64; 512]) };
    for (k, e) in t.iter_mut().enumerate() {
        let a = pa + k * PAGE;
        *e = if k * PAGE < usable { pool_page(true, a, true, false) } else { kernel_page(a) };
    }
    *slot_entry(va) = table as u64 | TABLE_OR_PAGE;
}

/// A moved frame's level-3 table (process.rs `arc_move`): every entry of the old table at `from`, its permissions kept (W^X, read-only, BTI's guarded bit, kernel-only), its output address the same page of the frame at `pa`. Written before the slot points at it.
pub fn retable(from: usize, to: usize, pa: usize) {
    let (a, b) = unsafe { (&*(from as *const [u64; 512]), &mut *(to as *mut [u64; 512])) };
    for (k, (e, n)) in a.iter().zip(b.iter_mut()).enumerate() {
        *n = if *e & 1 == 0 { 0 } else { (*e & !OA) | ((pa + k * PAGE) as u64 & OA) };
    }
}

/// After an arc's frames were copied (a move): the instruction side made to see the code's new copies. Each page EL0 may execute (UXN clear) is cleaned to the point of unification unless the data cache is coherent there already (CTR_EL0.IDC), then the instruction cache invalidated unless it snoops (CTR_EL0.DIC). A native arc is executable whole; a masked one only its code pages.
pub fn sync_exec(va: usize, len: usize) {
    // The weakest of every core's CTR_EL0 (`CTR_ALL`): a move made on an A715 must reach an A510's instruction fetch as well.
    let ctr = ctr_note();
    if ctr & (1 << 28) == 0 {
        let mut a = va;
        while a < va + len {
            if page_entry(a).is_some_and(|e| *e & UXN == 0) {
                let mut l = a;
                while l < a + PAGE {
                    unsafe { asm!("dc cvau, {}", in(reg) l) };
                    l += 64;
                }
            }
            a += PAGE;
        }
    }
    unsafe { asm!("dsb ish") };
    if ctr & (1 << 29) == 0 {
        unsafe { asm!("ic ialluis") };
    }
    unsafe { asm!("dsb ish", "isb") };
}

/// The level-2 entry of window slot `va`. A slot whose tables were never made (`tables_ready`) is a bug in the caller: fail loud.
fn slot_entry(va: usize) -> &'static mut u64 {
    let l2 = slot_l2(va).expect("a window slot mapped without its tables (cachemap::tables_ready)");
    unsafe { &mut (*(l2 as *mut [u64; 512]))[(va >> 21) & 511] }
}

/// The kernel heap's window (kheap.rs): the 2 MiB block at `va` maps frame `pa` (Normal write-back, the kernel's alone, never executable: a frame's own mapping, `frame_block`), or nothing. Its tables were made at the window's opening (`tables_ready`). Call `mapped` after a growth, `surface_unmapped` after an unmapping.
pub fn kheap_map(va: usize, pa: Option<usize>) {
    *slot_entry(va) = match pa {
        Some(pa) => frame_block(vhe(), pa),
        None => 0,
    };
}

/// The frame the kernel heap's window maps at `va` (`kheap_map`), by its address.
pub fn kheap_pa(va: usize) -> usize {
    (*slot_entry(va) & OA) as usize
}

/// The level-3 table mapped at window slot `va`, None while the slot is unmapped (or no table above it was ever made).
pub fn slot_table(va: usize) -> Option<usize> {
    let l2 = slot_l2(va)?;
    next_table(unsafe { (*(l2 as *const [u64; 512]))[(va >> 21) & 511] })
}

/// Point window slot `va` at another level-3 table (a frame's, frames.rs `table`), or unmap it (0). Call `unmapped` for the slot before its old frame is used again.
pub fn set_slot(va: usize, table: usize) {
    *slot_entry(va) = if table == 0 { 0 } else { table as u64 | TABLE_OR_PAGE };
}

/// After mapping slots that were unmapped: the tables written before any core walks them. A slot going from invalid to valid needs no invalidation (no TLB holds an invalid entry).
pub fn mapped() {
    unsafe { asm!("dsb ish", "isb") };
}

/// After unmapping or remapping the window `[va, va + len)`: every core's TLB forgets it before its old frames are zeroed or handed on. Page by page up to 8 MiB; past that the whole TLB at once (one instruction, where a 200 MB arc would take 51,200).
pub fn unmapped(va: usize, len: usize) {
    unsafe {
        asm!("dsb ish");
        if len > 8 << 20 {
            asm!("tlbi vmalle1is");
        } else {
            let mut a = va;
            while a < va + len {
                asm!("tlbi vae1is, {x}", x = in(reg) (a as u64) >> 12);
                a += PAGE;
            }
        }
        tlbi_done();
    }
}

/// The level-3 entry of the page at `a` in an arc's window; None outside the windows or in an unmapped slot.
fn page_entry(a: usize) -> Option<&'static mut u64> {
    if a < ARC_VA.0 || a >= ARC_VA.1 {
        return None;
    }
    let t = slot_table(a)?;
    Some(unsafe { &mut (*(t as *mut [u64; 512]))[(a / PAGE) % 512] })
}

/// Point the surfaces' window's 2 MiB block at `va` (inside `SURF_VA`, 2 MiB aligned) at the frame at `pa`: Normal write-back, EL0 read/write, never executable (the old carve-out's mapping, `pool` with UXN). Call `surface_unmapped` for the blocks once they are written: a block that held another frame (a surface's, or the blank) must leave every core's TLB before that frame is used again.
pub fn surface_map(va: usize, pa: usize) {
    let e = unsafe { &mut (*(&raw mut L2_SURF)).0[(va / MIB2) % 512] };
    *e = pool(vhe(), pa, BLOCK) | UXN;
}

/// Point the GPU blocks' window's 2 MiB block at `va` (inside `GPUB_VA`, 2 MiB aligned) at the frame at `pa`, mapped as a surface's frame is (Normal write-back, EL0 read/write, never executable). Call `surface_unmapped` over the blocks once they are written.
pub fn gpub_map(va: usize, pa: usize) {
    let off = va - GPUB_VA.0;
    let e = unsafe { &mut (*(&raw mut L2_GPUB))[off / GIB].0[(off / MIB2) % 512] };
    *e = pool(vhe(), pa, BLOCK) | UXN;
}

/// A frame of the pool at its own address made the GPU service's (`on`: Normal non-cacheable, EL0 read and write, never executable, as `gpu-mem`'s blocks are, `dma_pool`), or the kernel's alone again (`frame_block`); process.rs `gpu_own_take` and `gpu_own_release` (2026-12-09, docs/GPU.md "The kernels' room").
/// At its own address because the service's GPU page tables name bus addresses and the service walks them by reading an entry and going where it points, as it always has in `gpu-mem`: a window elsewhere would need the reverse of every entry.
/// The block's entry is made invalid and every core's TLB told before the new one is written (its attributes change, cached to not or back): nothing reads the frame meanwhile, since it is taken from the pool and given to no one yet, or its holder has just given it up. Under the kernel lock.
pub fn frame_service(pa: usize, on: bool) {
    // A frame's GiB walks a level-2 table (`enable` wrote the frame's block there as `frame_block`): none there is an address that is no frame of the pool, a bug in the caller, loud.
    let t = next_table(unsafe { (*(&raw const L1)).0[pa / GIB] }).expect("cachemap: no level-2 table over a frame of the pool");
    let e = unsafe { &mut (*(t as *mut [u64; 512]))[(pa / MIB2) % 512] };
    *e = 0;
    surface_unmapped(pa, MIB2);
    *e = if on { dma_pool(vhe(), pa, BLOCK) } else { frame_block(vhe(), pa) };
    mapped();
}

/// Whether the 2 MiB block at `pa` is, at its own address in the kernel's map now, one block of Normal write-back memory: a frame of the pool the kernel holds alone (`frame_block`), a block of the kernel's window, or a Normal block a system program was given at boot.
/// What the census's RAM image reads, and all it reads (census.rs, docs/DEVICE-PAGE.md "What is read"): a read of such a block is a read of ordinary DRAM thru a valid cacheable entry, which cannot fault and changes nothing.
/// False for everything else: Device memory, non-cacheable memory (a DMA buffer, a frame the GPU service holds: `frame_service`), a block cut into pages (the kernel's DMA pages), an entry made invalid while its attributes change, and every GiB that is one Device block.
/// Under the kernel lock, and the answer holds only while it is held: `frame_service` rewrites a frame's own entry under that lock, thru an invalid entry.
pub fn own_normal(pa: usize) -> bool {
    let Some(t) = next_table(unsafe { (*(&raw const L1)).0[pa / GIB] }) else { return false };
    let e = unsafe { (*(t as *const [u64; 512]))[(pa / MIB2) % 512] };
    e & 0b11 == BLOCK && e & (7 << 2) == ATTR_NORMAL && e & OA == pa as u64
}

/// The kernel's window (its image, stack, heap, staging slot and the heap's second region), for the census's classes.
pub fn window() -> (usize, usize) {
    WINDOW
}

/// The shared regions' window (2026-11-24, docs/KERNEL.md "Shared regions"): each server's pool a GiB of addresses here, pool j at `SHARE_VA.0 + j * GIB`, its frames mapped from the GiB's start as it grows (share.rs `pool`), Normal write-back, EL0 read/write, never executable, as a GPU block's.
/// Its upper half is the pools' views (2026-11-26, KERNEL.md "Views"): pool j's frames again at `SHARE_VA.0 + (j + SHARE_POOLS) * GIB`, EL0 read-only (AP[2], which binds EL2 too in the VHE regime), never executable, so a holder given a run read-only reaches it thru a pair into this mirror and cannot write it.
/// The same address in every process (one map for all, as the surfaces' and the blocks' windows), so a word of a ring is one waiting address whoever waits on it, and a masked holder reaches its run thru a handle (a run of a power of two at an offset aligned to it, inside a GiB aligned to a GiB).
/// Its level-2 tables are taken from the pool as a GiB is first used (`share_map`), so the window costs addresses until a pool holds a frame: 128 GiBs from G#60_0000_0000 to the top of the 39-bit space that TTBR0 walks, free of every other window.
pub const SHARE_VA: (usize, usize) = (0x60_0000_0000, 0x80_0000_0000);
pub const SHARE_POOL_MOST: usize = GIB;
/// How many pools the window holds: its lower half (the upper is their read-only mirrors).
pub const SHARE_POOLS: usize = (SHARE_VA.1 - SHARE_VA.0) / GIB / 2;
const _: () = assert!(SHARE_VA.0 % GIB == 0 && SHARE_VA.0 >= GPUB_VA.1 && SHARE_VA.1 <= 0x80_0000_0000, "the shared regions' window: GiB-aligned, above the GPU blocks, inside the 39-bit space");

/// Point the shared regions' window's 2 MiB block at `va` (inside `SHARE_VA`, 2 MiB aligned) at the frame at `pa`, Normal write-back, EL0 read/write, never executable; its GiB's level-2 table made first when it has none (`table_take`). False when the pool has no frame for that table: nothing is mapped then. Call `surface_unmapped` over the blocks once they are written.
pub fn share_map(va: usize, pa: usize) -> bool {
    share_map_as(va, pa, false)
}

/// `share_map` read-only: the block at `va` (in the window's upper half, a pool's mirror) maps frame `pa` EL0 read-only, never executable.
pub fn share_view_map(va: usize, pa: usize) -> bool {
    share_map_as(va, pa, true)
}

fn share_map_as(va: usize, pa: usize, read_only: bool) -> bool {
    let l1 = unsafe { &mut (*(&raw mut L1)).0 };
    let e1 = &mut l1[va / GIB];
    let t = match next_table(*e1) {
        Some(t) => t,
        None => {
            let Some(t) = table_take() else { return false };
            *e1 = t as u64 | TABLE_OR_PAGE;
            mapped();
            t
        }
    };
    unsafe { (*(t as *mut [u64; 512]))[(va / MIB2) % 512] = pool(vhe(), pa, BLOCK) | UXN | if read_only { AP_RO } else { 0 } };
    true
}

/// After `surface_map` or `gpub_map` over `[va, va + len)`: the table written before any core walks it, and every core's TLB told to forget the old blocks (one invalidation a block: a block's entry covers all of it).
pub fn surface_unmapped(va: usize, len: usize) {
    unsafe {
        asm!("dsb ish");
        let mut a = va;
        while a < va + len {
            asm!("tlbi vae1is, {x}", x = in(reg) (a as u64) >> 12);
            a += MIB2;
        }
        tlbi_done();
    }
}
