//! The seed's log: lines of text in Android's pstore console ring, where the kernel and the hv write theirs and where a warm reset leaves them (kernel/src/platform.rs `pstore`, `tools/husky-pstore.sh` reads it), and one stage word in the report page.
//! Nothing is written while the ring has no signature, or with a header that points outside it: the header is another system's to make.

use crate::board;
use core::ptr::{read_volatile, write_volatile};

/// A piece of a line.
pub trait Piece {
    fn put(&self, out: &mut dyn FnMut(u8));
}

impl Piece for &str {
    fn put(&self, out: &mut dyn FnMut(u8)) {
        for &b in self.as_bytes() {
            out(b);
        }
    }
}

/// A number as `G#` and its hexadecimal digits, no leading zeros.
pub struct Hex(pub u64);

impl Piece for Hex {
    fn put(&self, out: &mut dyn FnMut(u8)) {
        out(b'G');
        out(b'#');
        let nibbles = (64 - (self.0 | 1).leading_zeros()).div_ceil(4);
        for i in (0..nibbles).rev() {
            out(b"0123456789ABCDEF"[(self.0 >> (4 * i)) as usize & 0xF]);
        }
    }
}

/// Bytes as hexadecimal digits: a hash's first bytes.
pub struct Bytes<'a>(pub &'a [u8]);

impl Piece for Bytes<'_> {
    fn put(&self, out: &mut dyn FnMut(u8)) {
        for &b in self.0 {
            out(b"0123456789ABCDEF"[(b >> 4) as usize]);
            out(b"0123456789ABCDEF"[(b & 0xF) as usize]);
        }
    }
}

/// One line into the pstore ring, its pieces in order and a newline.
pub fn line(pieces: &[&dyn Piece]) {
    unsafe {
        if read_volatile(board::PSTORE as *const u32) != 0x4347_4244 {
            return;
        }
        let mut start = read_volatile((board::PSTORE + 4) as *const u32);
        let mut size = read_volatile((board::PSTORE + 8) as *const u32);
        // WHY: the header is written by others (the bootloader, Linux, the hv). PROOF: a start or a size past the ring would put these bytes outside the 2 MiB zone, over whatever lies beyond it.
        if start >= board::PSTORE_ROOM || size > board::PSTORE_ROOM {
            return;
        }
        let mut put = |b: u8| {
            write_volatile((board::PSTORE + 12 + start as usize) as *mut u8, b);
            start = if start + 1 >= board::PSTORE_ROOM { 0 } else { start + 1 };
            if size < board::PSTORE_ROOM {
                size += 1;
            }
        };
        for p in pieces {
            p.put(&mut put);
        }
        put(b'\n');
        write_volatile((board::PSTORE + 4) as *mut u32, start);
        write_volatile((board::PSTORE + 8) as *mut u32, size);
        core::arch::asm!("dsb sy");
    }
}

/// One of the seed's entry words (`board::ENTRY`), in DRAM as it is made, map or no map, as the stage word is.
pub fn word(i: usize, v: u64) {
    // The index is a constant at every call, each below `board::ENTRY_WORDS`.
    let at = board::ENTRY + 8 * i;
    unsafe {
        write_volatile(at as *mut u64, v);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) at as u64);
    }
}

/// What the seed was entered with, before it changes any of it (main.rs calls this first): the entry words 0 to 7, the rest cleared for this run.
/// Why: the seed is entered three ways (the bootloader's gate, a kernel's restart, the hv's jump from a running Android), each on a core and in a state another program left, and a run that stops says nothing else about that state.
/// `cptr` and `entered` are the stub's: CPTR_EL2 before it cleared TFP, and the counter at the first instruction.
pub fn entry(el: u64, cptr: u64, entered: u64) {
    for i in 0..board::ENTRY_WORDS {
        word(i, 0);
    }
    word(0, entered);
    let (mpidr, daif, pan): (u64, u64, u64);
    // PAN by its encoding (S3_0_C4_C2_3): the assembler takes the name only with the feature named, and every core of this board has it.
    unsafe { core::arch::asm!("mrs {m}, mpidr_el1", "mrs {d}, daif", "mrs {p}, s3_0_c4_c2_3", m = out(reg) mpidr, d = out(reg) daif, p = out(reg) pan) };
    word(1, mpidr);
    word(5, daif | pan | el << 2);
    if el != 2 {
        return;
    }
    let (sctlr, hcr): (u64, u64);
    unsafe { core::arch::asm!("mrs {s}, sctlr_el2", "mrs {h}, hcr_el2", s = out(reg) sctlr, h = out(reg) hcr) };
    word(2, sctlr);
    word(3, hcr);
    word(4, cptr);
    // The watchdogs' registers are read only with the MMU found off, where every address is reachable: under a map the seed did not make, theirs may not be in it.
    if sctlr & 1 == 0 {
        for (k, &w) in board::WATCHDOGS.iter().enumerate() {
            let (con, count) = unsafe { (read_volatile(w as *const u32), read_volatile((w + 8) as *const u32)) };
            word(6 + k, con as u64 | (count as u64) << 32);
        }
    }
}

/// How many stages this boot has passed, which is where the next one's time goes.
static mut PASSED: usize = 0;

/// The seed's stage: `G#5EED_00` and the stage number, in the report page. A reset leaves the last one written.
/// Beside it the time of every stage, in the order passed: the stage number in the top byte and the counter (CNTPCT) below it, a word a stage from `board::TIMES`.
/// A boot passes at most A#12 stages (1, G#11, 2, G#21 to G#26 with G#27 in place of G#23 where the flash was found powered, 3, 4, 5, or a halt in place of the rest), and `board::TIMES_WORDS` is exactly that many, the words after them being the seed's own SError, crash and stage words, so the count needs no check; a stage added to that path needs a word found for it first.
/// The page is mapped non-cacheable under the seed's map (map.rs), so both stores are in DRAM as they are made, map or no map.
pub fn stage(n: u8) {
    unsafe {
        let t: u64;
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) t);
        let at = board::TIMES + 8 * PASSED;
        PASSED += 1;
        write_volatile(at as *mut u64, (n as u64) << 56 | t & 0x00FF_FFFF_FFFF_FFFF);
        core::arch::asm!("dc civac, {a}", a = in(reg) at as u64);
        write_volatile(board::STAGE as *mut u64, 0x5EED_0000 | n as u64);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) board::STAGE as u64);
    }
}
