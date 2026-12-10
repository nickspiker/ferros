//! The seed's own map: an identity translation at EL2 with the MMU, the data cache and the instruction cache on while the seed works, and all of it put back before the jump.
//!
//! Why: with the MMU off every data access is Device memory, uncached. Measured on husky 2026-12-10: a kernel of 6,884,560 bytes read and verified in 40.5 s, about 170 KiB a second.
//! It translates nothing (virtual = physical). The nearest working code for this SoC is the kernel's (kernel/src/cachemap.rs), and the register values are its non-VHE ones.
//! NOT RUN ON A DEVICE (docs/SEED.md "As built").
//!
//! What is mapped, and nothing else is (an access anywhere else is a translation fault, the crash stage G#5EED_DEAD with its syndrome and address):
//! - The kernel's room, from the 2 MiB block of the load address up to the seed: Normal write-back, read and write, never executable.
//! - The seed: its text read-only and executable (so SCTLR's WXN, whatever the bootloader left it, cannot take the seed's own code away), its read-only data read-only, the rest read and write, never executable. One page below the stack is left unmapped, so a stack that overruns faults.
//! - The UFS driver's pages (`.bss.dma.ufs`: the transfer descriptors, the command and response UPIUs, the one data block): Normal non-cacheable, as the kernel maps them (cachemap.rs: "so DMA never needs cache maintenance"). The driver's own cache upkeep round every command still runs and does nothing there. Chosen because it is the configuration the kernel has run this driver in on this SoC; a block's 4 KiB is copied out of it once, uncached, into cached memory, where all the hashing happens. The kernel's bytes are never DMA'd into the load address: `Disk::read` copies each block there.
//! - The pstore ring and the report page: Normal non-cacheable. Both must be in DRAM at the moment of a reset the seed does not see coming (the watchdog's), and the crash vector stores there with no cache upkeep, so no write to them may wait in a cache.
//! - The registers the seed and the driver touch (board.rs `DEVICE_BLOCKS`): Device-nGnRnE, 2 MiB blocks.
//!
//! Only at EL2 with HCR_EL2.E2H clear and the MMU off as found, which is how the bootloader enters on husky. Anywhere else (EL1, where no path enters today) no map is made and the seed runs as it did on 2026-12-10, MMU off and slow, and says so.
//!
//! No allocator: the tables are eight pages of the seed's .bss, each with one fixed use.

use crate::board;
use core::arch::asm;

unsafe extern "C" {
    static _start: u8;
    static __rodata_start: u8;
    static __data_start: u8;
    static __dma_ufs_start: u8;
    static __dma_ufs_end: u8;
    static __stack_guard: u8;
    static __stack_top: u8;
}

const PAGE: usize = 1 << 12;
const MIB2: usize = 1 << 21;
const GIB: usize = 1 << 30;

#[repr(C, align(4096))]
struct Table([u64; 512]);

/// Level 1: 512 entries of 1 GiB (a 39-bit address space; everything the seed touches is below 4 GiB).
static mut L1: Table = Table([0; 512]);
/// Level 2 for the GiB the registers lie in.
static mut L2_DEVICE: Table = Table([0; 512]);
/// Level 2 for the GiB the kernel's room and the seed lie in.
static mut L2_RAM: Table = Table([0; 512]);
/// Level 2 for the GiB the pstore ring and the report page lie in.
static mut L2_KEPT: Table = Table([0; 512]);
/// Level 3 for the seed's own 2 MiB block.
static mut L3_SEED: Table = Table([0; 512]);
/// Level 3 for the 2 MiB blocks from the pstore ring's first page to the report page.
static mut L3_KEPT: [Table; KEPT_BLOCKS] = [const { Table([0; 512]) }; KEPT_BLOCKS];

/// The pstore ring: 2 MiB from `board::PSTORE`.
const PSTORE: (usize, usize) = (board::PSTORE, board::PSTORE + MIB2);
/// The report page.
const REPORT: usize = board::STAGE & !(PAGE - 1);
const KEPT_FIRST: usize = PSTORE.0 & !(MIB2 - 1);
const KEPT_BLOCKS: usize = ((REPORT + MIB2) & !(MIB2 - 1)) - KEPT_FIRST >> 21;

// What the tables below take as given, proven here at build time from the board's numbers (the seed's own place is held by seed/aarch64.ld's ASSERTs).
const _: () = {
    assert!(REPORT >= PSTORE.1, "the report page above the pstore ring");
    assert!(KEPT_FIRST / GIB == (REPORT + PAGE - 1) / GIB, "the pstore ring and the report page in one GiB");
    assert!(board::REPORT_BLOCK & !(PAGE - 1) == REPORT && board::REPORT_BLOCK % 64 == 0, "the seed's sixteen words in one page");
    let mut i = 0;
    while i < board::DEVICE_BLOCKS.len() {
        assert!(board::DEVICE_BLOCKS[i] % MIB2 == 0 && board::DEVICE_BLOCKS[i] / GIB == board::DEVICE_BLOCKS[0] / GIB, "the registers in whole 2 MiB blocks of one GiB");
        i += 1;
    }
    assert!(board::DEVICE_BLOCKS[0] / GIB != board::LOAD / GIB && KEPT_FIRST / GIB != board::LOAD / GIB && KEPT_FIRST / GIB != board::DEVICE_BLOCKS[0] / GIB, "three GiB, a level-2 table each");
};

// MAIR_EL2, as the kernel's: Attr0 Device-nGnRnE (G#00), Attr1 Normal write-back (G#FF), Attr2 Normal non-cacheable (G#44).
const MAIR: u64 = 0x00 | (0xFF << 8) | (0x44 << 16);
const ATTR_DEVICE: u64 = 0 << 2;
const ATTR_NORMAL: u64 = 1 << 2;
const ATTR_NC: u64 = 2 << 2;
// Descriptor bits of the EL2 regime without VHE: AP[1] (bit 6) is RES1, AP[2] (bit 7) read-only, SH inner shareable (bits 9:8), AF (bit 10), one XN (bit 54).
const AP_EL2: u64 = 1 << 6;
const READ_ONLY: u64 = 1 << 7;
const SH_INNER: u64 = 3 << 8;
const AF: u64 = 1 << 10;
const XN: u64 = 1 << 54;
const BLOCK: u64 = 0b01;
const TABLE_OR_PAGE: u64 = 0b11;
/// TCR_EL2 without VHE: T0SZ A#25 (39 bits, the walk from level 1), write-back walks, inner shareable, 4 KiB granule, 40-bit physical addresses, RES1 bits 23 and 31 (the kernel's value before its address space grew to 48 bits).
const TCR: u64 = 25 | (1 << 8) | (1 << 10) | (3 << 12) | (2 << 16) | (1 << 23) | (1 << 31);
const HCR_E2H: u64 = 1 << 34;

fn device(at: usize) -> u64 {
    at as u64 | BLOCK | ATTR_DEVICE | AF | AP_EL2 | XN
}
fn normal(at: usize, kind: u64) -> u64 {
    at as u64 | kind | ATTR_NORMAL | SH_INNER | AF | AP_EL2 | XN
}
fn uncached(at: usize) -> u64 {
    at as u64 | TABLE_OR_PAGE | ATTR_NC | SH_INNER | AF | AP_EL2 | XN
}

/// The translation registers as the bootloader left them: put back before the jump.
pub struct Found {
    pub sctlr: u64,
    tcr: u64,
    ttbr: u64,
    mair: u64,
}

/// The data cache's line in bytes (CTR_EL0.DminLine), as ferros_hal's cache upkeep reads it.
fn cache_line() -> usize {
    let ctr: u64;
    unsafe { asm!("mrs {}, ctr_el0", out(reg) ctr) };
    4 << ((ctr >> 16) & 0xF)
}

/// Drop every data cache line over `[start, end)` without writing it back.
/// For memory about to be written whole thru the cache, or just written with the MMU off: a line the bootloader left over it would otherwise be merged with the seed's bytes, or written back over them.
pub fn discard(start: usize, end: usize) {
    let line = cache_line();
    let mut a = start & !(line - 1);
    unsafe {
        asm!("dsb sy");
        while a < end {
            asm!("dc ivac, {}", in(reg) a);
            a += line;
        }
        asm!("dsb sy");
    }
}

/// Whether the seed can make its map here: at EL2, in the regime without VHE, with the MMU off as the bootloader leaves it.
pub fn fits(el: u64) -> bool {
    if el != 2 {
        return false;
    }
    let (hcr, sctlr): (u64, u64);
    unsafe { asm!("mrs {h}, hcr_el2", "mrs {s}, sctlr_el2", h = out(reg) hcr, s = out(reg) sctlr) };
    hcr & HCR_E2H == 0 && sctlr & 1 == 0
}

/// Build the tables and turn the MMU and both caches on. Only where `fits` said yes.
pub fn on() -> Found {
    let (start, rodata, data) = (&raw const _start as usize, &raw const __rodata_start as usize, &raw const __data_start as usize);
    let (dma0, dma1) = (&raw const __dma_ufs_start as usize, &raw const __dma_ufs_end as usize);
    let (guard, top) = (&raw const __stack_guard as usize, &raw const __stack_top as usize);
    // The seed's 2 MiB block: the linker script holds the whole seed, stack included, inside it, and holds it to the load address's GiB.
    let own = start & !(MIB2 - 1);
    unsafe {
        let (l1, l2d, l2r, l2k) = (&mut (*(&raw mut L1)).0, &mut (*(&raw mut L2_DEVICE)).0, &mut (*(&raw mut L2_RAM)).0, &mut (*(&raw mut L2_KEPT)).0);
        // The registers.
        for &block in &board::DEVICE_BLOCKS {
            l2d[(block % GIB) / MIB2] = device(block);
        }
        l1[board::DEVICE_BLOCKS[0] / GIB] = &raw const L2_DEVICE as u64 | TABLE_OR_PAGE;
        // The kernel's room below the seed's block, in whole blocks.
        let mut block = board::LOAD & !(MIB2 - 1);
        while block < own {
            l2r[(block % GIB) / MIB2] = normal(block, BLOCK);
            block += MIB2;
        }
        // The seed's block, page by page: the room's last pages, the text, the read-only data, the driver's pages, the rest; the stack's guard and everything past the stack stay invalid.
        let l3 = &mut (*(&raw mut L3_SEED)).0;
        for (i, e) in l3.iter_mut().enumerate() {
            let page = own + i * PAGE;
            *e = if page < start {
                normal(page, TABLE_OR_PAGE)
            } else if page < rodata {
                normal(page, TABLE_OR_PAGE) & !XN | READ_ONLY
            } else if page < data {
                normal(page, TABLE_OR_PAGE) | READ_ONLY
            } else if page >= dma0 && page < dma1 {
                uncached(page)
            } else if page < top && page != guard {
                normal(page, TABLE_OR_PAGE)
            } else {
                0
            };
        }
        l2r[(own % GIB) / MIB2] = &raw const L3_SEED as u64 | TABLE_OR_PAGE;
        l1[own / GIB] = &raw const L2_RAM as u64 | TABLE_OR_PAGE;
        // The pstore ring's pages and the report page, and no other page of their blocks: what lies beside them is other owners' memory, and Normal memory may be read ahead of the program.
        let l3k = &mut *(&raw mut L3_KEPT);
        for (b, table) in l3k.iter_mut().enumerate() {
            for (i, e) in table.0.iter_mut().enumerate() {
                let page = KEPT_FIRST + b * MIB2 + i * PAGE;
                *e = if (page >= PSTORE.0 && page < PSTORE.1) || page == REPORT { uncached(page) } else { 0 };
            }
            l2k[(KEPT_FIRST % GIB) / MIB2 + b] = &raw const table.0 as u64 | TABLE_OR_PAGE;
        }
        l1[KEPT_FIRST / GIB] = &raw const L2_KEPT as u64 | TABLE_OR_PAGE;

        // Everything of the seed went to DRAM with the MMU off, the tables just written among it. Lines the bootloader left over the seed are dropped before that memory becomes cacheable, the table walker's view of the tables included.
        discard(start, top);
        let (sctlr, tcr, ttbr, mair): (u64, u64, u64, u64);
        asm!("mrs {s}, sctlr_el2", "mrs {t}, tcr_el2", "mrs {b}, ttbr0_el2", "mrs {m}, mair_el2", s = out(reg) sctlr, t = out(reg) tcr, b = out(reg) ttbr, m = out(reg) mair);
        asm!(
            "msr mair_el2, {mair}",
            "msr tcr_el2, {tcr}",
            "msr ttbr0_el2, {ttbr}",
            "isb",
            "tlbi alle2",
            "dsb sy",
            "isb",
            // M (bit 0), C (bit 2), I (bit A#12); every other bit as found.
            "msr sctlr_el2, {on}",
            "isb",
            mair = in(reg) MAIR,
            tcr = in(reg) TCR,
            ttbr = in(reg) &raw const L1 as u64,
            on = in(reg) sctlr | 1 | 1 << 2 | 1 << 12,
        );
        Found { sctlr, tcr, ttbr, mair }
    }
}

/// The end of the seed: every line it may have left in the data cache written to DRAM and dropped, the MMU and the caches off, the translation registers as found, the TLB and the instruction cache invalidated, and the kernel entered as the bootloader enters it (kernel/src/main.rs `_entry`: MMU off, the device tree in x0).
/// `wrote` is how many bytes from the load address the reader may have written (the kernel's own, and a refused kernel's before it).
/// One block of assembly that touches no memory between the first line cleaned and the jump, the stack included: a line dirtied after its cleaning would stay in the cache with the cache off, and be written over whatever the kernel keeps there when the kernel's own map evicts it.
/// The last store is the stage word G#5EED_0006, made with the MMU off, so a boot that ends at stage 5 died inside this block.
pub fn off_and_jump(found: &Found, wrote: usize, dtb: usize) -> ! {
    let line = cache_line();
    let (start, top) = (&raw const _start as usize, &raw const __stack_top as usize);
    let guard = &raw const __stack_guard as usize;
    unsafe {
        asm!(
            // The three walks count in registers of their own (x9, x10, x11), never in an operand's.
            // An operand given as `in` is the compiler's to share: the first build walked `x4`, which held the load address as `{entry}` does, the compiler gave both one register, and the jump went to the end of the kernel's bytes instead of its start (measured on husky 2026-12-10: an undefined instruction at G#8071_0D00).
            // Every operand below is in a named register for the same reason, none of them x9 to x11, and the jump is thru x4, which nothing writes.
            // The stage word's address is `board::STAGE`, made at the end from its two halves (board.rs proves it has no more).
            "    mov     x9, x4",
            "    mov     x10, x6",
            "    mov     x11, x8",
            // The kernel's bytes.
            "2:  cmp     x9, x5",
            "    b.hs    3f",
            "    dc      civac, x9",
            "    add     x9, x9, x13",
            "    b       2b",
            // The seed, from its first byte to the guard page (unmapped: a cache operation on it would fault), then the stack.
            "3:  cmp     x10, x7",
            "    b.hs    4f",
            "    dc      civac, x10",
            "    add     x10, x10, x13",
            "    b       3b",
            "4:  cmp     x11, x12",
            "    b.hs    5f",
            "    dc      civac, x11",
            "    add     x11, x11, x13",
            "    b       4b",
            "5:  dsb     sy",
            "    msr     sctlr_el2, x14",
            "    isb",
            "    msr     ttbr0_el2, x15",
            "    msr     tcr_el2, x16",
            "    msr     mair_el2, x17",
            "    isb",
            "    tlbi    alle2",
            "    ic      iallu",
            "    dsb     sy",
            "    isb",
            "    movz    x9, #0x0006",
            "    movk    x9, #0x5EED, lsl #16",
            "    movz    x10, #{stage_lo}",
            "    movk    x10, #{stage_hi}, lsl #16",
            "    str     x9, [x10]",
            "    dsb     sy",
            "    br      x4",
            stage_lo = const board::STAGE & 0xFFFF,
            stage_hi = const board::STAGE >> 16,
            in("x4") board::LOAD,
            in("x5") board::LOAD + wrote,
            in("x6") start,
            in("x7") guard,
            in("x8") guard + PAGE,
            in("x12") top,
            in("x13") line,
            in("x14") found.sctlr,
            in("x15") found.ttbr,
            in("x16") found.tcr,
            in("x17") found.mair,
            in("x0") dtb,
            in("x1") 0usize,
            in("x2") 0usize,
            in("x3") 0usize,
            options(noreturn),
        );
    }
}
