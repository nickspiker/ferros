//! The flash brought up cold: the bootloader leaves the UFS device powered off (kernel/src/cold_ufs.rs has how that was found).
//!
//! The same steps the kernel takes on a cold boot, in the same order, with the same driver (ferros_hal ufs.rs `full_init`, `read_block_lun`):
//! the S2MPU fence, the DMA made non-coherent, the device's VCC on, the link from a host reset, one read of block 0, then the ferros partition found by name in LU 0's GPT.
//! The fence and the power-on are the kernel's (kernel/src/s2mpu.rs `fill` and `install`, cold_ufs.rs `power_on_device`), copied here because they live in the kernel and not in ferros_hal; the fence is narrower, UFS's own pages and nothing else.
//! One thing here writes the flash: `Disk`'s `Writes`, which the reader calls for the try-once mark and nothing else (ferros_seedcore mark.rs: pages of the root ring, on both halves).

use crate::board;
use crate::log::{line, Hex};
use core::ptr::{read_volatile, write_volatile};
use ferros_hal::ufs::UfsController;
use ferros_seedcore::{Block, Blocks, Half, Unread, Unwritten, Writes};

unsafe extern "C" {
    static __dma_ufs_start: u8;
    static __dma_ufs_end: u8;
}

fn rd(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn wr(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}

fn ticks() -> u64 {
    let t: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) t) };
    t
}
fn tick_hz() -> u64 {
    let f: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) f) };
    f
}

/// Wait `1 / (1 << shift)` of a second: the settle times of the power rail, as the kernel waits them.
fn settle(shift: u32) {
    let (t0, span) = (ticks(), tick_hz() >> shift);
    while ticks().wrapping_sub(t0) < span {
        crate::kill::check();
        core::hint::spin_loop();
    }
}

// S2MPU v9 registers (kernel/src/s2mpu.rs, from pkvm-s2mpu's kvm_s2mpu.h).
const CTRL0: usize = 0x000;
const CFG: usize = 0x010;
const INTERRUPT_ENABLE_PER_VID_SET: usize = 0x020;
const INTERRUPT_CLEAR: usize = 0x02C;
const PROT_EN_PER_VID_SET: usize = 0x050;
const VERSION: usize = 0x060;
const STATUS: usize = 0x068;
const ERR_RESP_PER_VID_SET: usize = 0x070;
const NUM_CONTEXT: usize = 0x100;
const CONTEXT_CFG_VALID_VID: usize = 0x104;
const ALL_INVALIDATION: usize = 0x1000;
const SYNC_CMD: usize = 0x102C;
const SYNC_COMP: usize = 0x1030;
const VIDS: usize = 1 << 3;
const GBS: usize = 1 << 6;

/// One GiB of 4 KiB permissions, four bits a page: 128 KiB, aligned to its size as the S2MPU's walker needs.
#[repr(C, align(131072))]
struct Smpt([u32; 1 << 15]);

static mut FENCE_TABLE: Smpt = Smpt([0; 1 << 15]);

/// Why the storage could not be brought up.
#[derive(Clone, Copy)]
pub enum Cold {
    /// The S2MPU is not the version this code knows, its invalidation never completed, or UFS's pages span two GiB (the code, G#E1 to G#E3, as the kernel numbers them).
    Fence(u32),
    /// The link did not come up: the step `full_init` failed at, and the NOP's completion status.
    Link(u32, u32),
    /// The link is up and block 0 of LU 0 did not read as a protective MBR.
    NoAnswer,
    /// LU 0 has no GPT header at block 1, or its entry size or place is not one this reader takes.
    NoTable,
    /// The table names no ferros partition.
    NoPartition,
    /// The ferros partition's blocks are not a range READ(10) can address, or it is shorter than two blocks.
    Shape,
}

/// The HSI2 S2MPU set so the UFS controller reaches the seed's own UFS pages and nothing else: the kernel's `fill` and `install` for one GiB and VID 0 (where UFS's traffic arrives, measured by the kernel).
fn fence() -> Result<(), Cold> {
    let base = board::S2MPU_HSI2;
    if rd(base + VERSION) & 0xFFFF_0000 != 0x9000_0000 {
        return Err(Cold::Fence(0xE1));
    }
    let (start, end) = (&raw const __dma_ufs_start as usize, &raw const __dma_ufs_end as usize);
    let gb = start >> 30;
    if (end - 1) >> 30 != gb {
        return Err(Cold::Fence(0xE3));
    }
    // The table: read and write (G#C) on UFS's pages, nothing on any other page of their GiB.
    let table = &raw mut FENCE_TABLE;
    for (w, e) in unsafe { (*table).0.iter_mut().enumerate() } {
        let mut v = 0u32;
        for n in 0..8 {
            let pa = (gb << 30) + ((w * 8 + n) << 12);
            if pa >= start && pa < end {
                v |= 0xC << (4 * n);
            }
        }
        *e = v;
    }
    unsafe { ferros_hal::mmio::cache_clean(table as usize, core::mem::size_of::<Smpt>()) };
    // Contexts: context i serves VID i, all valid.
    let contexts = (rd(base + NUM_CONTEXT) & 0xF) as usize;
    let mut ctx = 0u32;
    for i in 0..VIDS {
        if i < contexts {
            ctx |= ((i as u32) | 8) << (4 * i);
        }
    }
    wr(base + CONTEXT_CFG_VALID_VID, ctx);
    // GiB 4 to 33 are fixed no-access in the hardware and have no entries.
    for vid in 0..VIDS {
        for g in (0..4).chain(34..GBS) {
            let (l1_table, l1_attr) = (base + 0x4000 + vid * 0x200 + g * 8, base + 0x4004 + vid * 0x200 + g * 8);
            if vid == 0 && g == gb {
                wr(l1_table, (table as usize >> 4) as u32);
                wr(l1_attr, 1);
            } else {
                wr(l1_attr, 0);
            }
        }
    }
    unsafe { core::arch::asm!("dsb sy") };
    wr(base + ALL_INVALIDATION, 1);
    wr(base + SYNC_CMD, 1);
    // The sync's deadline, 1/128 s: a real one (an S2MPU that never completes must end as a typed failure, not a hang the watchdog ends).
    let (t0, span) = (ticks(), tick_hz() >> 7);
    while rd(base + SYNC_COMP) & 1 == 0 || rd(base + STATUS) & 3 == 3 {
        if ticks().wrapping_sub(t0) > span {
            return Err(Cold::Fence(0xE2));
        }
    }
    wr(base + INTERRUPT_CLEAR, 0xFF);
    wr(base + ERR_RESP_PER_VID_SET, 0xFF);
    wr(base + INTERRUPT_ENABLE_PER_VID_SET, 0xFF);
    wr(base + CTRL0, 0);
    wr(base + PROT_EN_PER_VID_SET, 0xFF);
    wr(base + CFG, 0);
    unsafe { core::arch::asm!("dsb sy") };
    Ok(())
}

/// The ferros partition's two halves over the live link.
pub struct Disk {
    ufs: UfsController,
    /// Each half's first block on LU 0.
    starts: [u32; 2],
    /// One half's length in blocks.
    half: u32,
}

impl Disk {
    /// A half's block as a block of LU 0.
    /// The core reads and writes only blocks below `half_blocks`, and `bring_up` proved both halves end at or below the partition's last block, itself below 2^32: the sum cannot wrap and cannot leave the partition.
    fn lba(&self, half: Half, block: u64) -> u32 {
        let base = match half {
            Half::Zero => self.starts[0],
            Half::One => self.starts[1],
        };
        base + block as u32
    }
}

impl Blocks for Disk {
    fn half_blocks(&self) -> u64 {
        self.half as u64
    }

    fn read(&mut self, half: Half, block: u64, into: &mut Block) -> Result<(), Unread> {
        // The kill chord, once a block: the read of a kernel is most of the seed's time, about 0.2 ms a block.
        crate::kill::check();
        if self.ufs.read_block_lun(0, self.lba(half, block)) != 0 || self.ufs.last_response_status() != 0 {
            return Err(Unread);
        }
        into.copy_from_slice(self.ufs.data_buffer());
        Ok(())
    }
}

/// The seed's one write, by the driver's write path as the kernel uses it: WRITE(10) of one block from the driver's data block, then SYNCHRONIZE CACHE, so the page is on the medium before the reader reads it back (the owner, 2026-11-22: a cache flush per commit).
/// NOT RUN ON A DEVICE.
impl Writes for Disk {
    fn write(&mut self, half: Half, block: u64, from: &Block) -> Result<(), Unwritten> {
        crate::kill::check();
        self.ufs.data_buffer_mut().copy_from_slice(from);
        if self.ufs.write_block_lun(0, self.lba(half, block)) != 0 || self.ufs.last_response_status() != 0 {
            return Err(Unwritten);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Unwritten> {
        if self.ufs.sync_cache_lun(0) { Ok(()) } else { Err(Unwritten) }
    }
}

fn le32(b: &[u8; 4096], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn le64(b: &[u8; 4096], at: usize) -> u64 {
    le32(b, at) as u64 | (le32(b, at + 4) as u64) << 32
}

/// The ferros partition in LU 0's GPT: (first block, last block). The kernel's own search (kernel/src/partfs.rs `find`), for one name on one LU, with no allocator.
fn partition(ufs: &UfsController) -> Result<(u64, u64), Cold> {
    if ufs.read_block_lun(0, 1) != 0 || ufs.last_response_status() != 0 {
        return Err(Cold::NoTable);
    }
    let h = *ufs.data_buffer();
    if &h[0..8] != b"EFI PART" {
        return Err(Cold::NoTable);
    }
    let (entries_at, count, size) = (le64(&h, 0x48), le32(&h, 0x50) as usize, le32(&h, 0x54) as usize);
    // WHY: the entry size and the entries' place are read from the flash. PROOF: a size of zero divides by zero below, one under 128 puts the name's bytes outside the entry, one above a block has no entry in a block; a place past 2^32 would be cut to 32 bits by READ(10) and another block read in its place.
    if size < 128 || size > 4096 || entries_at > u32::MAX as u64 {
        return Err(Cold::NoTable);
    }
    let per_block = 4096 / size;
    // The count is the header's own: a table that lies about it sends this walk to blocks that fail to read or hold no such name, and either ends it.
    let mut i = 0usize;
    while i < count {
        let block = entries_at + (i / per_block) as u64;
        crate::kill::check();
        // WHY and PROOF: as for the entries' place above, for each block of entries after it.
        if block > u32::MAX as u64 || ufs.read_block_lun(0, block as u32) != 0 || ufs.last_response_status() != 0 {
            return Err(Cold::NoTable);
        }
        let b = *ufs.data_buffer();
        for e in 0..per_block {
            if i >= count {
                break;
            }
            i += 1;
            // Inside the block: `e` is below `per_block`, and `per_block` entries of `size` bytes fit 4096.
            let at = e * size;
            // The name: UTF-16LE from byte 56 of the entry, ended by a zero unit.
            let name = &b[at + 56..at + 128];
            let n = board::PARTITION.len();
            let matches = (0..n).all(|k| name[2 * k] == board::PARTITION[k] && name[2 * k + 1] == 0) && name[2 * n] == 0 && name[2 * n + 1] == 0;
            if matches {
                return Ok((le64(&b, at + 32), le64(&b, at + 40)));
            }
        }
    }
    Err(Cold::NoPartition)
}

/// The storage, from the state the bootloader leaves it in to block reads of the ferros partition's two halves. Every step is a line in the log before and after.
/// Each step is a stage mark too (G#21 to G#26, and G#27 in place of G#23 where the rail was found on; log.rs `stage`), since the bootloader starts the log's ring anew and the marks are what a reset leaves.
pub fn bring_up() -> Result<Disk, Cold> {
    line(&[&"ferros seed: UFS: S2MPU fence"]);
    crate::log::stage(0x21);
    fence()?;
    crate::log::stage(0x22);
    // Non-coherent DMA, as the kernel runs UFS: the driver does its own cache upkeep round every command.
    wr(board::SYSREG_UFS_DMA, rd(board::SYSREG_UFS_DMA) & !0x3);
    unsafe { core::arch::asm!("dsb sy") };

    // The device's VCC: gpp0-1 an output, driven high, then 1/256 s for the rail (the kernel waits 4 ms).
    let (con, dat) = (rd(board::GPP0), rd(board::GPP0 + 4));
    crate::log::word(8, con as u64 | (dat as u64) << 32);
    // The rail found on: something before the seed powered the device (a kernel that restarts by a jump to the seed, or an hv's jump), and its link may be live with a command of its own in it.
    // Nothing of it is adopted: the rail is cut first, so the device forgets the link and whatever it was doing, and the cold path below starts it from nothing.
    // The rule and the time are the kernel's (kernel/src/cold_ufs.rs `bring_up`, the jump's path): `full_init` on a live link with no cut came up, served the first reads, "then lost a command minutes later, every time" (2026-10-23), and with VCC off for 1/64 s first it brought the disk up on every jump (2026-11-03, 2026-11-04).
    // The bootloader leaves the rail off (DAT bit 1 clear), and a boot from it takes the path it always took, no cut and no wait.
    let live = dat & (1 << 1) != 0;
    wr(board::GPP0, (con & !(0xF << 4)) | (1 << 4));
    if live {
        line(&[&"ferros seed: UFS: the device's VCC was found on (gpp0 CON ", &Hex(con as u64), &" DAT ", &Hex(dat as u64), &"): cut for 1/64 s, nothing of the link before adopted, then the cold power-on"]);
        wr(board::GPP0 + 4, dat & !(1 << 1));
        unsafe { core::arch::asm!("dsb sy") };
        settle(6);
    } else {
        line(&[&"ferros seed: UFS: device power on (gpp0 CON ", &Hex(con as u64), &" DAT ", &Hex(dat as u64), &" as found: the rail off)"]);
    }
    wr(board::GPP0 + 4, rd(board::GPP0 + 4) | (1 << 1));
    unsafe { core::arch::asm!("dsb sy") };
    settle(8);

    // The stage says which path ran: G#23 the rail found off, G#27 the rail found on and cut first.
    crate::log::stage(if live { 0x27 } else { 0x23 });
    line(&[&"ferros seed: UFS: link startup"]);
    let ufs = UfsController::new(board::UFS);
    let report = ufs.full_init();
    crate::log::stage(0x24);
    crate::log::word(9, report.steps as u64 | (report.fail_step as u64) << 32);
    crate::log::word(10, report.nop_ocs as u64 | (report.linkstartup_tries as u64) << 32);
    crate::kill::check();
    line(&[&"ferros seed: UFS: full_init steps ", &Hex(report.steps as u64), &" failed step ", &Hex(report.fail_step as u64), &" NOP ", &Hex(report.nop_ocs as u64), &" link startup tries ", &Hex(report.linkstartup_tries as u64)]);
    if report.fail_step != 0 && report.nop_ocs != 0 {
        return Err(Cold::Link(report.fail_step, report.nop_ocs));
    }
    // The first reads take the power-on UNIT ATTENTION; block 0 is the protective MBR.
    let mut answers = false;
    for _ in 0..4 {
        crate::kill::check();
        if ufs.read_block_lun(0, 0) == 0 {
            let d = ufs.data_buffer();
            if d[0x1FE] == 0x55 && d[0x1FF] == 0xAA {
                answers = true;
                break;
            }
        }
    }
    if !answers {
        return Err(Cold::NoAnswer);
    }
    crate::log::stage(0x25);
    line(&[&"ferros seed: UFS: block 0 reads"]);

    let (first, last) = partition(&ufs)?;
    crate::log::stage(0x26);
    // WHY: the partition's ends are read from the table. PROOF: an end below the start wraps the length; an end past 2^32 is cut to 32 bits by READ(10), so a block of another partition would be read; a partition under two blocks has halves of none.
    if last < first || last > u32::MAX as u64 || last - first < 1 {
        return Err(Cold::Shape);
    }
    // Two halves of the same length, the partition's length halved and rounded down: half 0 from its first block, half 1 right after it. An odd block at the end belongs to neither.
    // The halving is the reader's own (ferros_seedcore `half_blocks`, `half_first`), the one a vault's writer uses too.
    // The casts keep every bit: the check above holds `last` to 32 bits, and a half's length and each half's first block are at most `last`.
    let length = last - first + 1;
    let half = ferros_seedcore::half_blocks(length) as u32;
    let starts = [Half::Zero, Half::One].map(|h| (first + ferros_seedcore::half_first(length, h)) as u32);
    line(&[&"ferros seed: partition at block ", &Hex(first), &", ", &Hex(length), &" blocks, each half ", &Hex(half as u64)]);
    Ok(Disk { ufs, starts, half })
}
