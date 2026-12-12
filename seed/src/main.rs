//! Ferros Seed — Trust Anchor (docs/SEED.md)
//!
//! The first ferros code that runs: it verifies itself, brings the flash up cold, finds the newest kernel in the vault, verifies it and jumps. Nothing else.
//!
//! No allocator (this binary names no global allocator and links nothing that needs one), no keys beyond the pinned public key, no interrupts, and one write to the flash: the try-once mark (step 3).
//! The kill chord is read where the seed waits (kill.rs), since no interrupt can bring it.
//!
//! ## Sequence
//!
//! 0. The stub: copy the seed from where it was loaded (the kernel's own address) to where it is linked, the SIMD registers untrapped at EL2, zero .bss, take the stack.
//! 1. Self-check: BLAKE3 of the seed's own bytes with the signature zeroed, Ed25519 under the built-in key.
//! 2. The flash, cold (cold.rs): S2MPU fence, device power, link startup, block 0, the ferros partition from LU 0's GPT.
//! 3. The reader (ferros_seedcore): root ring, spine, the kernel to start, its furrows into the load address, its size, hash and signature; then, for an unproven kernel not tried before, the try-once mark: a root entry appended on both halves (the seed's one write).
//! 4. The jump: the caches cleaned and off, the kernel entered at the load address with the device tree in x0, as the bootloader enters it.
//!
//! From the start of Rust to the jump the seed runs under its own identity map with the MMU and both caches on (map.rs), at EL2; that map has not run on a device.
//! Every step is a line in the pstore ring and a stage word in the report page (log.rs). A failure is a line that names it, then a halt.
//! What has run on a device and what has not: docs/SEED.md "As built".

#![no_std]
#![no_main]

mod board;
mod cold;
mod kill;
mod log;
mod map;

use ferros_seedcore::{boot, Event, Fail, Halt, Scratch, Trust, Watch, Which};
use log::{line, stage, Bytes, Hex};

// ---------------------------------------------------------------------------
// Linker symbols
// ---------------------------------------------------------------------------

unsafe extern "C" {
    static _start: u8;
    static __bss_start: u8;
}

// ---------------------------------------------------------------------------
// Ed25519 public key (32 bytes): a build input, patched in by ferros-mkimg seed
// ---------------------------------------------------------------------------

#[unsafe(link_section = ".rodata.pubkey")]
#[used]
static PUBKEY: [u8; 32] = [0u8; 32];

// ---------------------------------------------------------------------------
// Ed25519 signature of the seed (64 bytes): patched in by ferros-mkimg seed; zero on an unsigned development build
// ---------------------------------------------------------------------------

#[unsafe(link_section = ".rodata.sig")]
#[used]
static SEED_SIG: [u8; 64] = [0u8; 64];

// ---------------------------------------------------------------------------
// The mark of a production seed (FERROS_PRODUCTION at the build): ferros-mkimg seed finds this symbol and refuses to make the image without a key
// ---------------------------------------------------------------------------

#[cfg(ferros_production)]
#[unsafe(link_section = ".rodata.production")]
#[unsafe(no_mangle)]
#[used]
static FERROS_SEED_PRODUCTION: u8 = 1;

// ========================================================================
// PE/COFF header + ARM64 Image header, then the stub
//
// The bootloader wants the ARM64 Image header (and a PE/COFF one behind it), as the kernel carries. The entry is page-aligned at G#1000.
// ========================================================================
core::arch::global_asm!(
    ".section .text.boot",
    ".globl _start",

    "_start:",
    // Offset 0x00: MZ magic — valid ARM64: add x13, x18, #0x16
    "    .long   0x91005A4D",
    // Offset 0x04: branch to _entry (past all headers)
    "    b       _entry",

    // Offset 0x08: text_offset (ARM64 Image header)
    "    .quad   0x80000",
    // Offset 0x10: image_size
    "    .quad   __seed_size",
    // Offset 0x18: flags — LE, 4K pages
    "    .quad   0x0A",
    // Offset 0x20-0x37: reserved
    "    .quad   0",
    "    .quad   0",
    "    .quad   0",
    // Offset 0x38: ARM64 magic
    "    .ascii  \"ARM\\x64\"",
    // Offset 0x3C: PE header offset
    "    .long   .Lpe_header - _start",

    // ---------- PE/COFF Header (at offset 0x40) ----------
    ".balign 4",
    ".Lpe_header:",
    "    .ascii  \"PE\\0\\0\"",

    // COFF header (20 bytes)
    "    .short  0xAA64",               // Machine: ARM64
    "    .short  1",                     // NumberOfSections
    "    .long   0",                     // TimeDateStamp
    "    .long   0",                     // PointerToSymbolTable
    "    .long   0",                     // NumberOfSymbols
    "    .short  .Lsection_table - .Loptional_header",  // SizeOfOptionalHeader
    "    .short  0x206",                 // Characteristics

    ".Loptional_header:",
    "    .short  0x20B",                 // Magic: PE32+
    "    .byte   0",                     // MajorLinkerVersion
    "    .byte   0",                     // MinorLinkerVersion
    "    .long   __seed_size - 0x1000",  // SizeOfCode
    "    .long   0",                     // SizeOfInitializedData
    "    .long   0",                     // SizeOfUninitializedData
    "    .long   0x1000",               // AddressOfEntryPoint
    "    .long   0x1000",               // BaseOfCode

    // PE32+ fields
    "    .quad   0",                     // ImageBase
    "    .long   0x1000",               // SectionAlignment
    "    .long   0x200",                 // FileAlignment
    "    .short  0",                     // MajorOperatingSystemVersion
    "    .short  0",                     // MinorOperatingSystemVersion
    "    .short  0",                     // MajorImageVersion
    "    .short  0",                     // MinorImageVersion
    "    .short  0",                     // MajorSubsystemVersion
    "    .short  0",                     // MinorSubsystemVersion
    "    .long   0",                     // Win32VersionValue
    "    .long   __seed_size",           // SizeOfImage
    "    .long   0x1000",               // SizeOfHeaders
    "    .long   0",                     // CheckSum
    "    .short  10",                    // Subsystem: EFI Application
    "    .short  0",                     // DllCharacteristics
    "    .quad   0",                     // SizeOfStackReserve
    "    .quad   0",                     // SizeOfStackCommit
    "    .quad   0",                     // SizeOfHeapReserve
    "    .quad   0",                     // SizeOfHeapCommit
    "    .long   0",                     // LoaderFlags
    "    .long   6",                     // NumberOfRvaAndSizes

    // Data directories (6 entries, all empty)
    "    .quad   0",                     // Export Table
    "    .quad   0",                     // Import Table
    "    .quad   0",                     // Resource Table
    "    .quad   0",                     // Exception Table
    "    .quad   0",                     // Certificate Table
    "    .quad   0",                     // Base Relocation Table

    ".Lsection_table:",
    "    .ascii  \".text\\0\\0\\0\"",    // Name
    "    .long   __seed_size - 0x1000",  // VirtualSize
    "    .long   0x1000",               // VirtualAddress
    "    .long   __bss_start - _start - 0x1000",  // SizeOfRawData
    "    .long   0x1000",               // PointerToRawData
    "    .long   0",                     // PointerToRelocations
    "    .long   0",                     // PointerToLinenumbers
    "    .short  0",                     // NumberOfRelocations
    "    .short  0",                     // NumberOfLinenumbers
    "    .long   0xE0000020",            // Characteristics

    // ---------- The stub (page-aligned at RVA 0x1000) ----------
    // Entered where the image was loaded (the kernel's own address) with the MMU off; linked at SEED_BASE. Everything before the branch to .Lrelocated is PC-relative.
    ".balign 0x1000",
    "_entry:",
    "    msr     daifset, #0xF",
    "    mov     x19, x0",                  // the device tree, from the bootloader
    "    mrs     x6, cntpct_el0",           // the counter at the first instruction, for the entry words (x6 and x7 are touched by nothing else in the stub; x21 to x28 are never used in this tree's hand-written code outside the key registers)
    // Stage G#5EED_00E0 in the report page: the first instruction ran.
    "    movz    x9, #{stage_lo}",
    "    movk    x9, #{stage_hi}, lsl #16",
    "    movz    x10, #0x00E0",
    "    movk    x10, #0x5EED, lsl #16",
    "    str     x10, [x9]",
    "    dsb     sy",
    // Copy [_start, __bss_start) from where it runs to where it is linked: the range the self-check hashes, sixteen bytes a step (both ends are page-aligned).
    "    adrp    x1, _start",
    "    add     x1, x1, :lo12:_start",
    "    ldr     x2, =_start",
    "    cmp     x1, x2",
    "    b.eq    2f",
    "    ldr     x3, =__bss_start",
    "1:  ldp     x4, x5, [x1], #16",
    "    stp     x4, x5, [x2], #16",
    "    cmp     x2, x3",
    "    b.lo    1b",
    "    dsb     sy",
    "    ic      iallu",
    "    dsb     sy",
    "    isb",
    "2:  ldr     x4, =.Lrelocated",
    "    br      x4",
    ".Lrelocated:",
    "    movz    x10, #0x00E1",
    "    movk    x10, #0x5EED, lsl #16",
    "    str     x10, [x9]",
    "    dsb     sy",
    // The vectors, at whichever level the seed was entered.
    "    mrs     x20, CurrentEL",
    "    lsr     x20, x20, #2",
    "    adr     x2, .Lseed_vectors",
    "    mov     x7, xzr",
    "    cmp     x20, #2",
    "    b.ne    3f",
    "    msr     vbar_el2, x2",
    // The SIMD registers untrapped at EL2: the seed's Rust uses them from its first function on (its build target has them), and a core that enters with CPTR_EL2.TFP set would trap at the first such instruction.
    // Each way in left it clear so far by its own doing (the bootloader; a kernel's restart, which puts the bootloader's value back); the hv's own core, which the jump from Android enters on, had the value EL3 left at its CPU_ON, written by nothing.
    // TFP is bit A#10 only in the layout without VHE (HCR_EL2.E2H, bit A#34, clear), so under VHE nothing is written. The value found goes to the entry words (x7); the kernel finds the register as the seed leaves it.
    "    mrs     x7, cptr_el2",
    "    mrs     x3, hcr_el2",
    "    tbnz    x3, #34, 4f",
    "    bic     x3, x7, #0x400",
    "    msr     cptr_el2, x3",
    "    b       4f",
    "3:  msr     vbar_el1, x2",
    "4:  isb",
    // Zero .bss, take the stack, enter Rust with the device tree and the level.
    "    ldr     x1, =__bss_start",
    "    ldr     x2, =__bss_end",
    "5:  cmp     x1, x2",
    "    b.hs    6f",
    "    str     xzr, [x1], #8",
    "    b       5b",
    "6:  ldr     x1, =__stack_top",
    "    mov     sp, x1",
    "    mov     x0, x19",
    "    mov     x1, x20",
    "    mov     x2, x7",
    "    mov     x3, x6",
    "    bl      seed_main",
    "7:  wfe",
    "    b       7b",
    ".ltorg",

    // Exception vectors: every one ends in the crash stage, G#5EED_DEAD in the report page with the syndrome and the faulting address beside it in the two words below, then a halt that reads the kill chord until the watchdog ends it.
    ".balign 0x800",
    ".Lseed_vectors:",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_serror",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_serror",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",
    ".balign 0x80",
    "    b .Lseed_crash",

    // An SError at the seed's own level: its syndrome into the report page and back, every register as it was (`take_serror`, the one place they are unmasked).
    ".Lseed_serror:",
    "    stp     x9, x10, [sp, #-16]!",
    "    movz    x9, #{serror_lo}",
    "    movk    x9, #{serror_hi}, lsl #16",
    "    mrs     x10, CurrentEL",
    "    cmp     x10, #8",
    "    b.ne    11f",
    "    mrs     x10, esr_el2",
    "    b       12f",
    "11: mrs     x10, esr_el1",
    "12: movk    x10, #0xA000, lsl #32",
    "    movk    x10, #0x5EED, lsl #48",
    "    str     x10, [x9]",
    "    ldp     x9, x10, [sp], #16",
    "    eret",

    ".Lseed_crash:",
    "    movz    x9, #{stage_lo}",
    "    movk    x9, #{stage_hi}, lsl #16",
    "    movz    x10, #0xDEAD",
    "    movk    x10, #0x5EED, lsl #16",
    // A fault taken inside the loop below finds the crash stage already written: the first fault's syndrome and address are kept.
    "    ldr     x11, [x9]",
    "    cmp     x11, x10",
    "    b.eq    13f",
    "    str     x10, [x9]",
    "    mrs     x11, CurrentEL",
    "    cmp     x11, #8",
    "    b.ne    8f",
    "    mrs     x12, esr_el2",
    "    mrs     x13, elr_el2",
    "    b       9f",
    "8:  mrs     x12, esr_el1",
    "    mrs     x13, elr_el1",
    "9:  stp     x12, x13, [x9, #-16]",
    "    dsb     sy",
    // The halt: the kill chord read until the watchdog resets (kill.rs has the rule and its one condition, kept here in x11: both pins read pressed only count once they have been read otherwise).
    // w12 becomes 1 where either pin reads released.
    "13: movz    x9, #{gpa4_lo}",
    "    movk    x9, #{gpa4_hi}, lsl #16",
    "    mov     x11, xzr",
    "10: ldr     w12, [x9]",
    "    ldr     w13, [x9, #{gpa6_off}]",
    "    lsr     w12, w12, #{down_pin}",
    "    lsr     w13, w13, #{up_pin}",
    "    orr     w12, w12, w13",
    "    and     w12, w12, #1",
    "    orr     x11, x11, x12",
    "    cbnz    w12, 10b",
    "    cbz     x11, 10b",
    // PSCI SYSTEM_OFF (G#8400_0008).
    "    movz    x0, #0x0008",
    "    movk    x0, #0x8400, lsl #16",
    "    smc     #0",
    "    b       10b",
    // The report words' addresses, in the two halves a `movz` and a `movk` take (board.rs proves they have no more).
    stage_lo = const board::STAGE & 0xFFFF,
    stage_hi = const board::STAGE >> 16,
    serror_lo = const board::SERROR & 0xFFFF,
    serror_hi = const board::SERROR >> 16,
    gpa4_lo = const board::GPA4_DAT & 0xFFFF,
    gpa4_hi = const board::GPA4_DAT >> 16,
    gpa6_off = const board::GPA6_DAT - board::GPA4_DAT,
    down_pin = const board::VOL_DOWN_PIN,
    up_pin = const board::VOL_UP_PIN,
);

// ---------------------------------------------------------------------------
// Rust entry
// ---------------------------------------------------------------------------

/// The two blocks the reader works in. In .bss: zeroed by the stub, outside the self-check's hash.
static mut SCRATCH: Scratch = Scratch::new();

fn counter() -> u64 {
    let t: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) t) };
    t
}

fn counter_hz() -> u64 {
    let f: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) f) };
    f
}

/// An SError this core had waiting (ISR_EL1.A), taken here, with its syndrome; None when none waited.
/// Why: the seed runs with SErrors masked, and one left waiting poisons every later call into EL3: the firmware sees it on entry, returns to the call, and the call never completes (kernel/src/platform.rs `take_serror`, read from the Pro's BL31).
/// Measured on husky 2026-12-10: after the flash's bring-up one waits (first seen as `full_init`'s device-init step ends), a firmware call made after it never returned, and the kernel started with it waiting stopped at its first firmware call.
/// What answers with the error is not found yet.
/// Taken as the kernel takes it: unmasked for one instruction, the vector keeps the syndrome in the report page (`board::SERROR`) and returns.
/// At EL2 the bootloader's HCR_EL2 routes a physical SError to EL1 (AMO clear), and one routed below the running level is never taken, unmasked or not: measured the same day, the first build of this unmasked and nothing came.
/// So AMO is set for that one instruction and put back.
pub(crate) fn take_serror(el: u64) -> Option<u32> {
    let isr: u64;
    unsafe { core::arch::asm!("dsb sy", "isb", "mrs {i}, isr_el1", i = out(reg) isr) };
    if isr & (1 << 8) == 0 {
        return None;
    }
    unsafe {
        core::ptr::write_volatile(board::SERROR as *mut u64, 0);
        if el == 2 {
            core::arch::asm!("mrs {h}, hcr_el2", "orr {a}, {h}, #0x20", "msr hcr_el2, {a}", "isb", "mrs {d}, daif", "msr daifclr, #4", "isb", "msr daif, {d}", "msr hcr_el2, {h}", "isb", h = out(reg) _, a = out(reg) _, d = out(reg) _);
        } else {
            core::arch::asm!("mrs {d}, daif", "msr daifclr, #4", "isb", "msr daif, {d}", d = out(reg) _);
        }
        Some(core::ptr::read_volatile(board::SERROR as *const u64) as u32)
    }
}

/// What the reader saw, each as a line, and the kernel's room kept right for the data cache as the reader fills it.
struct Lines {
    /// Whether the seed's map is on: the room is cached memory then.
    mapped: bool,
    /// The most bytes from the load address any kernel of this boot was about to fill: what the jump writes out of the cache and drops.
    most: usize,
}

impl Watch for Lines {
    fn note(&mut self, event: Event) {
        match event {
            Event::SecondHalfServed(block) => line(&[&"ferros seed: block ", &Hex(block), &" bad on half 0, served by half 1"]),
            Event::BothHalvesFailed(block) => line(&[&"ferros seed: block ", &Hex(block), &" bad on both halves"]),
            Event::Root(r) => {
                line(&[&"ferros seed: root entry ", &Hex(r.generation), &": spine of 2^", &Hex(r.ring_log2 as u64), &" at ", &Hex(r.at), &", was ", &Hex(r.was), &", since ", &Hex(r.since)]);
                if let Some(tried) = r.tried {
                    line(&[&"ferros seed: root entry: a boot before this one tried kernel ", &Bytes(&tried[..8])]);
                }
            }
            Event::SpineHead { residence, was, generation } => line(&[&"ferros seed: spine entry ", &Hex(generation), &" in the residence at ", &Hex(residence), &if was { " (the one before: the current one holds none)" } else { "" }]),
            Event::Trying(which) => line(&[&"ferros seed: reading ", &name(which)]),
            Event::Filling(_, size) => {
                // The reader sends this only for a size that fits the room (ferros_seedcore `load`), so the range is mapped and is the room's.
                let size = size as usize;
                if size > self.most {
                    self.most = size;
                }
                if self.mapped {
                    map::discard(board::LOAD, board::LOAD + size);
                }
            }
            Event::Failed(which, fail) => {
                let (why, n) = fail_words(fail);
                line(&[&"ferros seed: ", &name(which), &" REFUSED: ", &why, &Hex(n)]);
            }
            Event::Marked(generation) => line(&[&"ferros seed: this kernel is unproven and untried: marked tried, root entry ", &Hex(generation)]),
            Event::MarkOnOneHalf => line(&[&"ferros seed: the try-once mark is on half 0 alone: half 1 did not take it"]),
            Event::MarkUnrecorded => line(&[&"ferros seed: THE TRY-ONCE MARK COULD NOT BE WRITTEN: this unproven kernel is not started while there is one before it"]),
        }
    }
}

fn name(which: Which) -> &'static str {
    match which {
        Which::Active => "the active kernel",
        Which::Before => "the kernel before",
    }
}

/// A failure in words, and the number that goes with it (the furrow's index, else 0).
fn fail_words(fail: Fail) -> (&'static str, u64) {
    match fail {
        Fail::SignatureKind => ("its signature is not Ed25519 of 64 bytes ", 0),
        Fail::Signature => ("NOT SIGNED BY THE EXPECTED KEY ", 0),
        Fail::Destination => ("longer than the room at the load address ", 0),
        Fail::RunPastHalf => ("a run past the half ", 0),
        Fail::Furrow(i) => ("a furrow bad on both halves, index ", i),
        Fail::Size => ("its furrows do not add up to its size ", 0),
        Fail::Hash => ("its bytes do not hash to its hash ", 0),
    }
}

#[unsafe(no_mangle)]
extern "C" fn seed_main(dtb: usize, el: u64, cptr: u64, entered: u64) -> ! {
    let t0 = counter();
    // What the seed was entered with, before anything below changes it; then the kill chord, read from here on wherever the seed waits.
    log::entry(el, cptr, entered);
    kill::start(el);
    kill::check();
    stage(1);
    // The seed's own map, with the MMU and both caches on from here to the jump (map.rs).
    // Where it does not fit (EL1, where no path enters today; EL2 under VHE or with the MMU already on, which no bootloader of ours leaves) nothing is changed: the MMU stays off, data is uncached, and the read of a kernel is as slow as it was measured on 2026-12-10.
    let found = if map::fits(el) { Some(map::on()) } else { None };
    stage(0x11);
    match &found {
        Some(f) => line(&[&"ferros seed: entered at EL ", &Hex(el), &", SCTLR as found ", &Hex(f.sctlr), &", device tree at ", &Hex(dtb as u64), &"; its own map is on, MMU and caches"]),
        None => line(&[&"ferros seed: entered at EL ", &Hex(el), &", device tree at ", &Hex(dtb as u64), &"; NO MAP OF ITS OWN HERE: MMU off, data uncached, slow"]),
    }

    // ---- 1: the seed's own integrity, before anything writes .data ----
    let public = read_pubkey();
    match self_verify(&public) {
        Own::Signed => line(&[&"ferros seed: self-check passed, key ", &Bytes(&public[..8])]),
        #[cfg(not(ferros_production))]
        Own::Unsigned => line(&[&"ferros seed: UNSIGNED DEVELOPMENT SEED (no key built in): no signature is checked, its own or a kernel's"]),
        Own::Bad => halt(0xF1, &[&"ferros seed: SEED INTEGRITY FAILURE"]),
    }
    // A production seed got here only by a signature that verified under its key, and holds every kernel to that key: it has no other trust to choose.
    #[cfg(ferros_production)]
    let trust = Trust::Pinned(&public);
    #[cfg(not(ferros_production))]
    let trust = if public == [0u8; 32] { Trust::Unsigned } else { Trust::Pinned(&public) };
    stage(2);

    // ---- 2: the flash, cold ----
    let mut disk = match cold::bring_up() {
        Ok(disk) => disk,
        Err(cold) => {
            let (why, a, b): (&str, u32, u32) = match cold {
                cold::Cold::Fence(code) => ("the S2MPU fence failed, code ", code, 0),
                cold::Cold::Link(step, nop) => ("the link did not come up: failed step and NOP status ", step, nop),
                cold::Cold::NoAnswer => ("the link is up and block 0 does not read ", 0, 0),
                cold::Cold::NoTable => ("LU 0 has no partition table this reader takes ", 0, 0),
                cold::Cold::NoPartition => ("the partition table names no ferros partition ", 0, 0),
                cold::Cold::Shape => ("the ferros partition is not a range the seed can read ", 0, 0),
            };
            halt(0xF2, &[&"ferros seed: STORAGE FAILURE: ", &why, &Hex(a as u64), &" ", &Hex(b as u64)]);
        }
    };
    if let Some(syndrome) = take_serror(el) {
        line(&[&"ferros seed: an SError was waiting after the flash came up, taken here: syndrome ", &Hex(syndrome as u64)]);
    }
    stage(3);

    // ---- 3: the kernel, from the vault into the load address ----
    // The room: from the load address up to the seed itself. A kernel longer than it is refused by the reader, never cut.
    let room = &raw const _start as usize - board::LOAD;
    let destination = unsafe { core::slice::from_raw_parts_mut(board::LOAD as *mut u8, room) };
    let scratch = unsafe { &mut *(&raw mut SCRATCH) };
    let mut lines = Lines { mapped: found.is_some(), most: 0 };
    let start = match boot(&mut disk, board::ROOT_GEOMETRY, trust, scratch, destination, &mut lines) {
        Ok(start) => start,
        Err(reason) => {
            let (why, n): (&str, u64) = match reason {
                Halt::RootRingPastHalf => ("the root ring is longer than a half of the partition ", 0),
                Halt::NoRoot => ("no root entry on either half: not a vault of this board's geometry ", 0),
                Halt::NoSpine => ("no spine entry in either residence the root names ", 0),
                Halt::NoKernel => ("the vault places no kernel ", 0),
                Halt::Kernel(_, fail) => fail_words(fail),
            };
            let which = if let Halt::Kernel(w, _) = reason { name(w) } else { "" };
            halt(0xF3, &[&"ferros seed: NO KERNEL TO START: ", &which, &" ", &why, &Hex(n)]);
        }
    };
    stage(4);
    log::word(11, ferros_hal::ufs::UFS_LOST.load(core::sync::atomic::Ordering::Relaxed) as u64);
    kill::check();
    let ms = (counter() - t0) * 1000 / counter_hz();
    line(&[&"ferros seed: starting ", &name(start.which), &" ", &Bytes(&start.hash[..8]), &", ", &Hex(start.size), &" bytes, spine entry ", &Hex(start.spine_generation), &", root entry ", &Hex(start.root_generation), &", after ms ", &Hex(ms)]);

    // ---- 4: the jump ----
    if let Some(syndrome) = take_serror(el) {
        line(&[&"ferros seed: an SError was waiting before the jump, taken here: syndrome ", &Hex(syndrome as u64)]);
    }
    stage(5);
    match &found {
        // Everything the seed wrote thru the cache goes to DRAM and out of the cache, the kernel's bytes above all; then the MMU and the caches off and the registers as found (map.rs).
        Some(found) => map::off_and_jump(found, lines.most, dtb),
        // No map was made and nothing was changed: the kernel's bytes are in DRAM already. The instruction cache may hold what ran at the load address before (the seed's own first instructions), so it is invalidated.
        None => unsafe {
            core::arch::asm!(
                "ic iallu",
                "dsb sy",
                "isb",
                "br {entry}",
                entry = in(reg) board::LOAD,
                in("x0") dtb,
                in("x1") 0usize,
                in("x2") 0usize,
                in("x3") 0usize,
                options(noreturn),
            )
        },
    }
}

// ---------------------------------------------------------------------------
// Self-verification
// ---------------------------------------------------------------------------

/// The built-in key, read thru volatile reads: the compiler must not fold the zero initializer, since ferros-mkimg patches the bytes after the link.
/// A byte a read: a volatile read of the whole array is compiled to 8-byte loads whatever the target's strict alignment says, the key sits where the linker puts a byte array (not on an 8-byte boundary), and with the MMU off such a load is an alignment fault.
/// Measured on husky 2026-12-10: the seed's first run stopped here, syndrome G#9600_0021 at the `ldp` of the key.
fn read_pubkey() -> [u8; 32] {
    let mut key = [0u8; 32];
    let at = &raw const PUBKEY as *const u8;
    for (i, b) in key.iter_mut().enumerate() {
        *b = unsafe { core::ptr::read_volatile(at.add(i)) };
    }
    key
}

enum Own {
    Signed,
    /// Signature and key both all zero: an unsigned development build. A production seed has no such state.
    #[cfg(not(ferros_production))]
    Unsigned,
    Bad,
}

/// The seed's own integrity: BLAKE3 of `_start..__bss_start` (the bytes the stub copied: no .bss, no stack) with the signature's 64 bytes taken as zero, and the Ed25519 signature under the built-in key over the labelled message for that hash (`ferros_seedcore::message`, the label "ferros seed zil"). What ferros-mkimg `seed` signs.
/// Run before anything writes .data.
fn self_verify(public: &[u8; 32]) -> Own {
    let start = &raw const _start as usize;
    let size = &raw const __bss_start as usize - start;
    // The signature lies in .rodata, inside the range, by the linker script.
    let at = (&raw const SEED_SIG) as usize - start;
    let own = unsafe { core::slice::from_raw_parts(start as *const u8, size) };
    let mut hasher = blake3::Hasher::new();
    hasher.update(&own[..at]);
    hasher.update(&[0u8; 64]);
    hasher.update(&own[at + 64..]);
    let hash = hasher.finalize();
    let signature = &own[at..at + 64];
    #[cfg(not(ferros_production))]
    if signature == [0u8; 64] && *public == [0u8; 32] {
        return Own::Unsigned;
    }
    // WHY: a production seed refuses a key of all zeros by name, before any arithmetic on it. PROOF: the key is 32 bytes a tool patched into the image, and all zeros is what an image nobody keyed holds; the refusal must not rest on how a library treats that point, since a key that verified here would be trusted for every kernel.
    #[cfg(ferros_production)]
    if *public == [0u8; 32] {
        return Own::Bad;
    }
    if ferros_seedcore::signed(ferros_seedcore::SEED_LABEL, public, hash.as_bytes(), signature) { Own::Signed } else { Own::Bad }
}

// ---------------------------------------------------------------------------
// Halt
// ---------------------------------------------------------------------------

/// The end of a boot that starts nothing: the reason as a line, the stage, and a wait the watchdog ends with a warm reset (which leaves both for the next boot to read).
/// The wait reads the kill chord (kill.rs): a `wfe` here had nothing to wake it, and the keys did nothing until the reset.
fn halt(code: u8, pieces: &[&dyn log::Piece]) -> ! {
    line(pieces);
    log::word(11, ferros_hal::ufs::UFS_LOST.load(core::sync::atomic::Ordering::Relaxed) as u64);
    stage(code);
    loop {
        kill::check();
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    halt(0xFF, &[&"ferros seed: PANIC"]);
}
