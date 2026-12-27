//! ferros hv — the thin EL2 layer under Android on husky (HV.md).
//!
//! Milestone 0, what this file does: ABL loads `boot_a`'s "kernel", which is this binary padded to G#18_0000 with the stock Linux Image appended, at G#8008_0000 and jumps here at EL2 with the MMU off and the DTB in x0. The hv copies itself to 64 MiB of the low DRAM bank (HV_BASE), zeroes its bss, copies the DTB next to itself with one node added (`/reserved-memory/hv@b2000000`, no-map, so Linux never allocates over it), programs EL2 so that EL1 sees a plain machine (timers, GIC system registers, pointer authentication, SVE, PMU, MTE all through; only SMC traps), and erets into the Linux Image at G#8020_0000 as EL1h.
//! From then on the hv runs only when Linux issues an SMC: PSCI calls that name a resume address (CPU_ON, CPU_SUSPEND, SYSTEM_SUSPEND) get that address swapped for `_secondary`, which brings the new or woken core up through the same EL2 setup and erets to where Linux wanted it; every other SMC is forwarded to EL3 unchanged.
//! Milestone 0: Android boots, runs and sleeps under a dormant hv (stage 2 off). Milestone 1 adds stage 2 behind the `hv_stage2` knob — a 40-bit IPA identity map, HCR_EL2.VM = 1 — proven transparent on hardware 2026-10-19; the register oracle (`hv_oracle`) unmaps a target's pages to trap and log them, proven on the touch SPI bus 2026-10-19; the UFS command firewall and the EL2 kill chord build on the same trap next.
//! Crumbs go to the ramoops result block at G#FD60_0000 from offset G#40 (ferros's own words are below it), where the next ferros boot reads them: +G#40 stage, +G#48 SMC traps, +G#50 CPU_ON count, +G#58 ESR of the last unexpected trap, +G#60 its ELR, +G#68 its FAR, +G#70 EL2 setup sub-stage, +G#78 ACTLR_EL2 as found, +G#80 trapped system-register accesses, +G#100 + core*16 the first such trap per core (ESR, ELR).

#![no_std]
#![no_main]
#![allow(unsafe_op_in_unsafe_fn)]

use core::arch::{asm, global_asm};
use core::ptr::{read_volatile, write_volatile};

/// 64 MiB in the LOW DRAM bank, just under the secure carveout at G#B620_0000 and clear of where ABL stages the boot images (G#A000_0000..G#AA00_0000) and keeps its heap (G#F8B3_C000). It was the last 64 MiB of DRAM (G#A_FC00_0000) first: the high bank reads as decayed cells after every reset, and Android under the hv lost cores to silent hangs after a minute of idling with nothing in the hv's log — consistent with that bank, or the hv's part of it, not being kept refreshed under deep idle either (2026-10-17).
/// The board (build.rs, FERROS_HV_BOARD): the last 64 MiB of husky's 12 GB, or akita's middle of the high bank (the top of its DRAM is out of reach at the handoff on its August boot chain, build.rs). Every other address in the reservation below is an offset from it, and ferros reads the same offsets (ferros_kernel board.rs hv_base).
const HV_BASE: u64 = if cfg!(hv_akita) { 0x9_0000_0000 } else if cfg!(hv_komodo) { 0xB_FC00_0000 } else { 0xA_FC00_0000 };
const HV_SIZE: u64 = 0x400_0000;
/// Where the patched DTB goes: the megabyte below the reserved region, ordinary RAM that Linux reserves itself once it has read the tree from there.
const DTB_COPY: u64 = HV_BASE - 0x10_0000;
const DTB_COPY_MAX: usize = 0x10_0000;
/// The Linux Image: right after the hv's pad in the blob ABL loaded, 2 MiB aligned as its header demands (its flags say "place anywhere").
const LINUX_ENTRY: u64 = 0x8020_0000;
/// The hv's report page: the last 64 KiB of its own reserved region. It sat at G#B610_0000 for a day, a page right under the secure DRAM carveout at G#B620_0000 — and the freezes under real use resolved into an asynchronous SError (bus error, syndrome G#BE000011) delivered to whichever core trapped next, which is what a write into a protected window looks like when the hv writes this page on every trap (2026-10-19). Nothing needs this page to survive a reset any more: the hv's words go into Android's pstore ring.
const REPORT: usize = (HV_BASE + 0x3FF_0000) as usize;
const REPORT_RESERVE: u64 = 0x10_0000;
/// Marker at REPORT + G#FF00: the previous boot ran the oracle (see stage2_base).
const ORACLE_ONESHOT: u64 = 0x4F52_4143_4C45_3131;

const STAGE_ENTERED: u64 = 0xA1;
const STAGE_DTB_DONE: u64 = 0xA2;
const STAGE_EL2_DONE: u64 = 0xA3;
const STAGE_ERET: u64 = 0xA4;
const STAGE_DTB_FAILED: u64 = 0xE1;
const STAGE_UNEXPECTED_TRAP: u64 = 0xE2;
const STAGE_PANIC: u64 = 0xE3;

global_asm!(include_str!("header.s"));

mod gate;

// A hv that hands Linux EL2 keeps nothing from it (not the ONCE page, not itself): a bisection knob, never in a production build.
const _: () = assert!(!(option_env!("FERROS_PRODUCTION").is_some() && cfg!(hv_linux_at_el2)), "a production hv never hands Linux EL2");

global_asm!(
    r#"
.section .text.boot, "ax"
.global _entry
_entry:
    msr     daifset, #0xF
    mov     x19, x0                     // DTB from ABL
    // Entry marks in the ramoops page (G#FD60_0FD8, MMU off so plain DRAM stores, surviving a watchdog reset): G#E0 here, G#E1 after the copy, G#E2 once running at HV_BASE, G#E3 in Rust before the first store into the reservation (akita, 2026-11-06: core 0 hung before the first stage mark).
    mov     x9, #0x0FD8
    movk    x9, #0xFD60, lsl #16
    mov     x10, #0xE0
    str     x10, [x9]
    dsb     sy
    // Copy [_start, __hv_copy_end) to HV_BASE. PC-relative source, absolute destination; the MMU is off so these are plain DRAM writes.
    adrp    x1, _start
    add     x1, x1, :lo12:_start
    ldr     x2, =HV_BASE
    ldr     x3, =__hv_copy_size
    add     x3, x3, x2
1:  ldp     x4, x5, [x1], #16
    stp     x4, x5, [x2], #16
    cmp     x2, x3
    b.lo    1b
    dsb     sy
    mov     x10, #0xE1
    str     x10, [x9]
    dsb     sy
    ic      iallu
    dsb     sy
    isb
    ldr     x4, =.Lrelocated
    br      x4
.Lrelocated:
    mov     x9, #0x0FD8
    movk    x9, #0xFD60, lsl #16
    mov     x10, #0xE2
    str     x10, [x9]
    dsb     sy
    // Zero bss, take the primary stack, enter Rust.
    ldr     x1, =__bss_start
    ldr     x2, =__bss_end
2:  cmp     x1, x2
    b.hs    3f
    str     xzr, [x1], #8
    b       2b
3:  ldr     x1, =__stacks
    add     sp, x1, #0x4000
    mov     x0, x19
    bl      hv_primary
4:  wfe
    b       4b

// A core PSCI started or woke at our address: x0 = the context Linux passed. Stack by the core's index in the table (hv_secondary looks it up and never returns).
.global _secondary
_secondary:
    msr     daifset, #0xF
    mov     x19, x0
    mrs     x1, mpidr_el1
    bl      core_index                  // x0 = 0..15 (leaf, no stack use)
    ldr     x1, =__stacks
    add     x0, x0, #1
    lsl     x0, x0, #14
    add     sp, x1, x0
    mov     x0, x19
    bl      hv_secondary
5:  wfe
    b       5b

// The hv's own core (hvcore, FERROS_HV_CORE): started by the hv itself with PSCI CPU_ON, never by Linux. Same stack slot rule as _secondary.
.global _hvcore
_hvcore:
    msr     daifset, #0xF
    mrs     x1, mpidr_el1
    bl      core_index
    ldr     x1, =__stacks
    add     x0, x0, #1
    lsl     x0, x0, #14
    add     sp, x1, x0
    bl      hv_core_main
7:  wfe
    b       7b

// Core 0 started by the hv core's jump: straight into the ferros image the jump copied to its link base, x0 = the saved device tree (CPU_ON's context).
.global _ferros_go
_ferros_go:
    msr     daifset, #0xF
    ic      iallu
    dsb     sy
    isb
    ldr     x1, =0x80080000
    br      x1

// Exception vectors (VBAR_EL2). Only "lower EL, AArch64, synchronous" does real work; everything else records itself and parks the core.
.balign 0x800
.global hv_vectors
hv_vectors:
    .org hv_vectors + 0x000
    b       unexpected
    .org hv_vectors + 0x080
    b       unexpected
    .org hv_vectors + 0x100
    b       unexpected
    .org hv_vectors + 0x180
    b       unexpected
    .org hv_vectors + 0x200
    b       unexpected
    .org hv_vectors + 0x280
    b       unexpected
    .org hv_vectors + 0x300
    b       unexpected
    .org hv_vectors + 0x380
    b       unexpected
    .org hv_vectors + 0x400
    b       lower_sync
    .org hv_vectors + 0x480
    b       unexpected
    .org hv_vectors + 0x500
    b       unexpected
    .org hv_vectors + 0x580
    b       unexpected
    .org hv_vectors + 0x600
    b       unexpected
    .org hv_vectors + 0x680
    b       unexpected
    .org hv_vectors + 0x700
    b       unexpected
    .org hv_vectors + 0x780
    b       unexpected

// x0..x17 are the SMC's arguments and results; the guest's x18..x30 are callee-saved by the Rust handler, sp_el1 and the system state are untouched.
lower_sync:
    sub     sp, sp, #0x100
    stp     x0, x1, [sp, #0x00]
    stp     x2, x3, [sp, #0x10]
    stp     x4, x5, [sp, #0x20]
    stp     x6, x7, [sp, #0x30]
    stp     x8, x9, [sp, #0x40]
    stp     x10, x11, [sp, #0x50]
    stp     x12, x13, [sp, #0x60]
    stp     x14, x15, [sp, #0x70]
    stp     x16, x17, [sp, #0x80]
    stp     x18, x19, [sp, #0x90]
    stp     x20, x21, [sp, #0xA0]
    stp     x22, x23, [sp, #0xB0]
    stp     x24, x25, [sp, #0xC0]
    stp     x26, x27, [sp, #0xD0]
    stp     x28, x29, [sp, #0xE0]
    str     x30, [sp, #0xF0]
    mov     x0, sp
    bl      hv_sync                     // frame index = register number; may rewrite any of x0..x30
    ldp     x0, x1, [sp, #0x00]
    ldp     x2, x3, [sp, #0x10]
    ldp     x4, x5, [sp, #0x20]
    ldp     x6, x7, [sp, #0x30]
    ldp     x8, x9, [sp, #0x40]
    ldp     x10, x11, [sp, #0x50]
    ldp     x12, x13, [sp, #0x60]
    ldp     x14, x15, [sp, #0x70]
    ldp     x16, x17, [sp, #0x80]
    ldp     x18, x19, [sp, #0x90]
    ldp     x20, x21, [sp, #0xA0]
    ldp     x22, x23, [sp, #0xB0]
    ldp     x24, x25, [sp, #0xC0]
    ldp     x26, x27, [sp, #0xD0]
    ldp     x28, x29, [sp, #0xE0]
    ldr     x30, [sp, #0xF0]
    add     sp, sp, #0x100
    eret

unexpected:
    mrs     x0, esr_el2
    mrs     x1, elr_el2
    mrs     x2, far_el2
    bl      hv_unexpected
6:  wfe
    b       6b


// Leaf: x1 = MPIDR → x0 = index into the per-core tables (Aff1 is the core number on this SoC: cluster-level affinity sits in Aff2 and the nine cores are numbered 0-8 in Aff1).
.global core_index
core_index:
    ubfx    x0, x1, #8, #4
    ret
"#
);

fn report(off: usize, v: u64) {
    if cfg!(hv_no_report) && off >= 0x48 {
        return;
    }
    unsafe {
        write_volatile((REPORT + off) as *mut u64, v);
        asm!("dc civac, {a}", "dsb sy", a = in(reg) (REPORT + off) as u64);
    }
}

/// The stage history in the ramoops page (G#FD60_0FD0), which survives the watchdog resets a failed boot ends in: each stage shifts in a byte, newest lowest. Read from ferros after a fallback to the other slot.
const STAGE_TRAIL: usize = 0xFD60_0FD0;
fn trail(s: u64) {
    unsafe {
        let p = STAGE_TRAIL as *mut u64;
        write_volatile(p, read_volatile(p) << 8 | (s & 0xFF));
        asm!("dc civac, {a}", "dsb sy", a = in(reg) p as u64);
    }
}

/// The suspend trail (G#FD60_0F40, u64 words in the ramoops page, kept through a warm reset, cleared when Android boots): what Android's sleeps did under the hv, so a hang in deep sleep (HV.md: the one path never measured) leaves its last steps for the boot after. 0 magic "SUSPEND1"; 1 system suspends entered; 2 the counter at the last; 3 the hv core's AFFINITY_INFO after it switched itself off (1: off); 4 what EL3 answered when a system suspend came back (it only returns on failure); 5 resumes after a system suspend; 6 the counter at the last; 7 the core it came back on; 8 CPU_SUSPENDs (idle); 9 the last one's core; 10 its power state; 11 the last CPU_SUSPEND's counter; 12 the hv core's own c2 power-downs asked (`hvcore::idle`); 13 of them refused by EL3; 14 the last answer that came back (a power-down that happens never answers); 15 the hv core's warm wakes out of c2.
const SUSP: usize = 0xFD60_0F40;
const SUSP_MAGIC: u64 = 0x5355_5350_454E_4431; // "SUSPEND1"
static mut SUSP_PENDING: bool = false;
fn susp(i: usize, v: u64, add: bool) {
    unsafe {
        let p = (SUSP + 8 * i) as *mut u64;
        write_volatile(p, if add { read_volatile(p).wrapping_add(v) } else { v });
        asm!("dc civac, {a}", "dsb sy", a = in(reg) p as u64);
    }
}
fn ticks() -> u64 {
    let t: u64;
    unsafe { asm!("mrs {t}, cntpct_el0", t = out(reg) t) };
    t
}

fn stage(s: u64) {
    report(0x40, s);
    trail(s);
    // Errors only, in slot 1 of the splash (magenta: DTB rebuild failed; green: an unexpected trap parked a core; yellow: panic). The progress greys (slots 0, 2, 3) were bring-up crumbs, invisible until the boot gate began pushing the restored splash as a frame (2026-10-20: grey bars above Google's logo) — removed.
    match s {
        STAGE_DTB_FAILED => splash::band(1, 0xFFFF_00FF),
        STAGE_UNEXPECTED_TRAP => splash::band(1, 0xFF00_FF00),
        STAGE_PANIC => splash::band(1, 0xFFFF_FF00),
        _ => {}
    }
}

fn bump(off: usize) {
    if cfg!(hv_no_report) && off != 0x50 {
        return;
    }
    unsafe {
        let p = (REPORT + off) as *mut u64;
        write_volatile(p, read_volatile(p).wrapping_add(1));
    }
}

/// Stage 2, identity: a 40-bit IPA space in 1 GiB blocks (level 1, two concatenated 4 KiB tables = 1024 entries), every block Normal write-back inner-shareable, read/write, access flag set; stage 1's attributes win for Device memory under the combining rules, so MMIO stays MMIO. What pKVM gives its host; the oracle and the M1 firewall unmap a block's pages from here so every access traps.
#[repr(C, align(8192))]
struct Stage2([u64; 1024]);
static mut STAGE2: Stage2 = Stage2([0; 1024]);

/// Descriptor low bits. Block (L1/L2): [1:0] = 0b01. Page (L3): [1:0] = 0b11. Both carry MemAttr[5:2] = 0b1111 (Normal WB in/out), S2AP[7:6] = 0b11 (RW), SH[9:8] = 0b11 (inner), AF[10] = 1. A table pointer is next-level-address | 0b11.
const S2_ATTR: u64 = (0b1111 << 2) | (0b11 << 6) | (0b11 << 8) | (1 << 10);
const S2_BLOCK: u64 = 0b01 | S2_ATTR;
const S2_PAGE: u64 = 0b11 | S2_ATTR;
const S2_ADDR: u64 = 0x0000_FFFF_FFFF_F000;

/// A next-level page table (512 × 8 bytes, 4 KiB, naturally aligned). Pools for splitting blocks down to pages: eight 1 GiB blocks and 64 2 MiB blocks can be refined; a target list that needs more stops at the pool's end (stage2_unmap refuses rather than overrun).
#[repr(C, align(4096))]
struct Tbl([u64; 512]);
static mut L2POOL: [Tbl; 8] = [const { Tbl([0; 512]) }; 8];
static mut L3POOL: [Tbl; 64] = [const { Tbl([0; 512]) }; 64];
static mut L2N: usize = 0;
static mut L3N: usize = 0;
static mut S2_READY: bool = false;

// The MMIO pages the oracle unmaps so their accesses trap and are logged, from FERROS_HV_ORACLE_PAGES at build time (build.rs); the default is the touch SPI controller (spi@111D0000).
include!(concat!(env!("OUT_DIR"), "/oracle_targets.rs"));

/// Next free table from a pool, or null when it is used up (the caller leaves that target mapped).
unsafe fn take_l2() -> *mut u64 {
    let n = read_volatile(&raw const L2N);
    if n >= (*(&raw const L2POOL)).len() {
        return core::ptr::null_mut();
    }
    write_volatile(&raw mut L2N, n + 1);
    (&raw mut L2POOL[n]) as *mut u64
}
unsafe fn take_l3() -> *mut u64 {
    let n = read_volatile(&raw const L3N);
    if n >= (*(&raw const L3POOL)).len() {
        return core::ptr::null_mut();
    }
    write_volatile(&raw mut L3N, n + 1);
    (&raw mut L3POOL[n]) as *mut u64
}

/// The level-2 table under the 1 GiB block holding `ipa`, splitting the block into 2 MiB identity blocks the first time; null when the pool is used up (the block stays whole).
unsafe fn stage2_l2(ipa: u64) -> *mut u64 {
    let s2 = (&raw mut STAGE2) as *mut u64;
    let l1i = (ipa >> 30) as usize;
    let e1 = read_volatile(s2.add(l1i));
    if e1 & 0b11 == 0b11 {
        return (e1 & S2_ADDR) as *mut u64;
    }
    let t = take_l2();
    if t.is_null() {
        return t;
    }
    for j in 0..512u64 {
        write_volatile(t.add(j as usize), (((l1i as u64) << 30) | (j << 21)) | S2_BLOCK);
    }
    write_volatile(s2.add(l1i), (t as u64 & S2_ADDR) | 0b11);
    t
}

/// Refine the map down to the 4 KiB page holding `ipa` and give it the descriptor `desc` (0: invalid, so an EL1&0 access to it faults to EL2, EC G#24). Splits the covering 1 GiB block into 2 MiB blocks and the covering 2 MiB block into 4 KiB pages, both identity, on the way down. Called once, on the primary, before any secondary starts. Whether it was done (false: a pool used up, the page left as it was).
unsafe fn stage2_page(ipa: u64, desc: u64) -> bool {
    let l2 = stage2_l2(ipa);
    if l2.is_null() {
        return false;
    }
    let l2i = ((ipa >> 21) & 0x1FF) as usize;
    let e2 = read_volatile(l2.add(l2i));
    let l3 = if e2 & 0b11 == 0b11 {
        (e2 & S2_ADDR) as *mut u64
    } else {
        let t = take_l3();
        if t.is_null() {
            return false;
        }
        let base2 = (ipa >> 21) << 21;
        for k in 0..512u64 {
            write_volatile(t.add(k as usize), (base2 | (k << 12)) | S2_PAGE);
        }
        write_volatile(l2.add(l2i), (t as u64 & S2_ADDR) | 0b11);
        t
    };
    write_volatile(l3.add(((ipa >> 12) & 0x1FF) as usize), desc);
    true
}

/// The page holding `ipa` unmapped (`stage2_page` with an invalid descriptor).
unsafe fn stage2_unmap(ipa: u64) {
    stage2_page(ipa, 0);
}

/// What Android may never write (owner, 2026-11-21: "Android cannot be started unless the attested identity chose to start it"; HV.md "What Android cannot write").
/// The ONCE page, G#FD60_0000: the gate's one-shot words (gate.rs ANDROID_ONCE, RECOVERY_ONCE, FERROS_ONCE), ferros's report block and the hv's own trails, in the pmsg half of ramoops. Mapped read-only: Android's pmsg ring runs thru it (its writes are dropped there, so its reads at the next boot find ferros's words where its own log was), and nothing of Android's can leave a word that starts Android or recovery at the next boot.
/// The hv's own 64 MiB (HV_BASE): its code, its stacks, these tables and its report page. Unmapped, a 2 MiB block at a time: a Linux with root could otherwise rewrite the hv that enforces the rest (the firewall, this page). Linux never maps it (the DTB's no-map node), so nothing honest is in the way.
/// DMA masters are not under this map (the S2MPUs fence them, HV.md); this is the CPUs' half.
const ONCE_PAGE: u64 = 0xFD60_0000;
/// A 4 KiB identity page, read-only for EL1&0 (S2AP 01), otherwise as `S2_PAGE`.
const S2_PAGE_RO: u64 = (S2_PAGE & !(0b11 << 6)) | (0b01 << 6);

/// Installed first in `stage2_base`, before any other target takes a table: two level-2 tables and one level-3 table of the pools, which are then still whole, so none of it can fail for want of a table. Where each part stands goes to report +G#D8 (bit 0 the ONCE page, bit 1 the hv's region), read by ferros after a jump.
unsafe fn stage2_protect() {
    let mut done = stage2_page(ONCE_PAGE, ONCE_PAGE | S2_PAGE_RO) as u64;
    let mut whole = true;
    let mut at = HV_BASE;
    while at < HV_BASE + HV_SIZE {
        let l2 = stage2_l2(at);
        if l2.is_null() {
            whole = false;
            break;
        }
        write_volatile(l2.add(((at >> 21) & 0x1FF) as usize), 0);
        at += 1 << 21;
    }
    done |= (whole as u64) << 1;
    report(0xD8, done);
    let mut h = [0u8; 16];
    pstore::log(&[b"\nferros hv: stage 2 keeps Linux off (bit 0 the ONCE page read-only, bit 1 the hv unmapped): ", pstore::hex(done, &mut h), b"\n"]);
}

/// The first stage-2 faults outside the UFS page, logged whole (the Pro's reset under the always-on stage 2, 2026-11-21): ESR, FAR, HPFAR, the address stage 1 gives FAR (AT S1E1R, PAR_EL1), ELR and the instruction there, SPSR, the guest's LR and Rt; then, after the handling, ISR_EL1 (a pending SError shows as bit 8).
static mut S2_RECORDED: u64 = 0;
const S2_RECORD_MAX: u64 = 16;

/// Stage 1's answer for an EL1 virtual address (PAR_EL1 after AT S1E1R), the guest's PAR_EL1 kept.
fn s1_par(va: u64) -> u64 {
    let (keep, par): (u64, u64);
    unsafe { asm!("mrs {k}, par_el1", "at s1e1r, {va}", "isb", "mrs {p}, par_el1", "msr par_el1, {k}", k = out(reg) keep, p = out(reg) par, va = in(reg) va) };
    par
}

/// Whether this fault gets a record (`S2_RECORDED`), logging its first half.
fn s2_record(esr: u64, frame: &[u64; 32]) -> bool {
    let (far, hpfar, elr, spsr): (u64, u64, u64, u64);
    unsafe { asm!("mrs {a}, far_el2", "mrs {b}, hpfar_el2", "mrs {c}, elr_el2", "mrs {d}, spsr_el2", a = out(reg) far, b = out(reg) hpfar, c = out(reg) elr, d = out(reg) spsr) };
    if (hpfar >> 4) << 12 == UFS_HCI {
        return false;
    }
    let n = unsafe { read_volatile(&raw const S2_RECORDED) };
    if n >= S2_RECORD_MAX {
        return false;
    }
    unsafe { write_volatile(&raw mut S2_RECORDED, n + 1) };
    let par = s1_par(far);
    let ipar = s1_par(elr);
    // The instruction itself, from where stage 1 puts ELR (DRAM: the kernel's text); 0 when stage 1 does not map it.
    let insn = if ipar & 1 == 0 { (unsafe { read_volatile((((ipar & 0xF_FFFF_FFFF_F000) | (elr & 0xFFF)) & !3) as *const u32) }) as u64 } else { 0 };
    let srt = ((esr >> 16) & 0x1F) as usize;
    let rt = if srt == 31 { 0 } else { frame[srt] };
    let mut h = [[0u8; 16]; 10];
    let [h0, h1, h2, h3, h4, h5, h6, h7, h8, h9] = &mut h;
    pstore::log(&[b"\nferros hv: S2 fault ESR ", pstore::hex(esr, h0), b" FAR ", pstore::hex(far, h1), b" HPFAR ", pstore::hex(hpfar, h2), b" PAR ", pstore::hex(par, h3), b" ELR ", pstore::hex(elr, h4), b" insn ", pstore::hex(insn, h5), b" SPSR ", pstore::hex(spsr, h6), b" LR ", pstore::hex(frame[30], h7), b" Rt ", pstore::hex(rt, h8), b" core ", pstore::hex(me_core(), h9), b"\n"]);
    true
}

/// The record's second half: ISR_EL1 once the access was handled.
fn s2_record_after() {
    let isr: u64;
    unsafe { asm!("dsb sy", "isb", "mrs {v}, isr_el1", v = out(reg) isr) };
    let mut h = [0u8; 16];
    pstore::log(&[b"\nferros hv: S2 fault handled, ISR_EL1 ", pstore::hex(isr, &mut h), b"\n"]);
}

/// Whether a stage-2 fault at `pa` is one of `stage2_protect`'s.
fn protected(pa: u64) -> bool {
    pa & !0xFFF == ONCE_PAGE || (HV_BASE..HV_BASE + HV_SIZE).contains(&pa)
}

/// The faulting access's physical address (identity map: IPA == PA), or None when it cannot be known (the guest then retries the instruction).
/// HPFAR_EL2 holds the IPA for a stage-2 translation or access flag fault, and for any fault on a stage-1 table walk (S1PTW), but it is UNKNOWN for a stage-2 permission fault (ARM ARM, HPFAR_EL2; KVM's `__populate_fault_info` resolves those with AT the same way). Measured on the Pro, 2026-11-21: Linux's write to the read-only ONCE page came with HPFAR G#8000_0000_0000_0000 (NS only, no address), so the address read as 0, the write missed `protected`, and the oracle path wrote 8 zero bytes to PA 0 from EL2; the SError that left (ISR_EL1 G#100) reset the device in Linux's early boot.
/// A permission fault is resolved thru stage 1 instead (AT S1E1R of FAR_EL2, the guest's PAR_EL1 kept): stage 2 is identity, so stage 1's output is the physical address. When stage 1 no longer maps FAR (another core changed it since the fault), None: the instruction faults again and is resolved then.
fn fault_pa(esr: u64) -> Option<u64> {
    let (far, hpfar): (u64, u64);
    unsafe { asm!("mrs {a}, far_el2", "mrs {b}, hpfar_el2", a = out(reg) far, b = out(reg) hpfar) };
    // DFSC G#C-G#F: a permission fault at level 0-3; S1PTW (bit 7): the fault was on a stage-1 table walk, where HPFAR is valid.
    let permission = (esr & 0x3C) == 0x0C && (esr >> 7) & 1 == 0;
    if !permission {
        return Some(((hpfar >> 4) << 12) | (far & 0xFFF));
    }
    let par = s1_par(far);
    if par & 1 == 1 {
        return None;
    }
    Some((par & 0xF_FFFF_FFFF_F000) | (far & 0xFFF))
}

/// An EL1&0 access `stage2_protect` refused: a write is dropped, a read answers 0, and the instruction is stepped past. Counted at report +G#C8 (writes) and +G#D0 (reads), the last address at +G#E0, the first eight in pstore.
/// A load or store without a syndrome (a pair, or one with writeback) is stepped past too, its registers untouched: Linux's own pmsg writes are single-register stores (memcpy_toio, ISV = 1), so only code that is not Linux's ring lands here.
fn refuse(esr: u64, pa: u64, frame: &mut [u64; 32]) {
    let (isv, wnr, srt) = ((esr >> 24) & 1, (esr >> 6) & 1, ((esr >> 16) & 0x1F) as usize);
    if isv == 1 && wnr == 0 && srt != 31 {
        frame[srt] = 0;
    }
    bump(if wnr == 1 { 0xC8 } else { 0xD0 });
    report(0xE0, pa);
    unsafe {
        if read_volatile((REPORT + 0xC8) as *const u64) + read_volatile((REPORT + 0xD0) as *const u64) <= 8 {
            let (elr, mut h0, mut h1, mut h2) = { let e: u64; asm!("mrs {v}, elr_el2", v = out(reg) e); (e, [0u8; 16], [0u8; 16], [0u8; 16]) };
            pstore::log(&[if wnr == 1 { b"\nferros hv: a write Android may not make, dropped: " as &[u8] } else { b"\nferros hv: a read Android may not make, answered 0: " }, pstore::hex(pa, &mut h0), b" from ", pstore::hex(elr, &mut h1), b" ESR ", pstore::hex(esr, &mut h2), b"\n"]);
        }
        let elr: u64;
        asm!("mrs {v}, elr_el2", v = out(reg) elr);
        asm!("msr elr_el2, {v}", v = in(reg) elr + 4);
    }
}

/// Single-step support for the oracle (FERROS_HV_ORACLE_STEP): per core, the page being stepped over and the guest state the step borrowed (SPSR_EL2 I/F bits, MDSCR_EL1, MDCR_EL2).
static mut STEP_PAGE: [u64; 16] = [0; 16];
static mut STEP_SAVED: [[u64; 3]; 16] = [[0; 3]; 16];

fn this_core() -> usize {
    let m: u64;
    unsafe { asm!("mrs {v}, mpidr_el1", v = out(reg) m) };
    ((m >> 8) & 0xF) as usize
}

/// Arm a single step of the guest's current instruction: SPSR.SS so the step runs exactly one instruction, I and F masked so no interrupt handler runs in the step, MDSCR_EL1.SS to enable stepping, MDCR_EL2.TDE so the step exception comes to EL2.
unsafe fn step_over(pa: u64) {
    let c = this_core();
    let (spsr, mdscr, mdcr): (u64, u64, u64);
    asm!("mrs {a}, spsr_el2", "mrs {b}, mdscr_el1", "mrs {c}, mdcr_el2", a = out(reg) spsr, b = out(reg) mdscr, c = out(reg) mdcr);
    write_volatile(&raw mut STEP_PAGE[c], pa & !0xFFF);
    write_volatile(&raw mut STEP_SAVED[c], [spsr & 0xC0, mdscr, mdcr]);
    asm!("msr spsr_el2, {a}", "msr mdscr_el1, {b}", "msr mdcr_el2, {c}", "isb", a = in(reg) spsr | 1 << 21 | 0xC0, b = in(reg) mdscr | 1, c = in(reg) mdcr | 1 << 8);
}

/// The step completed: trap the page again, give back the borrowed state.
unsafe fn step_done() {
    let c = this_core();
    let page = read_volatile(&raw const STEP_PAGE[c]);
    let [ifb, mdscr, mdcr] = read_volatile(&raw const STEP_SAVED[c]);
    if page != 0 {
        stage2_rearm(page);
        write_volatile(&raw mut STEP_PAGE[c], 0);
    }
    let spsr: u64;
    asm!("mrs {a}, spsr_el2", a = out(reg) spsr);
    asm!("msr spsr_el2, {a}", "msr mdscr_el1, {b}", "msr mdcr_el2, {c}", "isb", a = in(reg) (spsr & !(1 << 21 | 0xC0)) | ifb, b = in(reg) mdscr, c = in(reg) mdcr);
    bump(0xC0);
}

/// Unmap a page whose 4 KiB descriptor already exists (a page `stage2_unmap` split out earlier and `stage2_remap` put back), with the TLB maintenance a live map needs.
unsafe fn stage2_rearm(ipa: u64) {
    let s2 = (&raw mut STAGE2) as *mut u64;
    let e1 = read_volatile(s2.add((ipa >> 30) as usize));
    if e1 & 0b11 != 0b11 {
        return;
    }
    let l2 = (e1 & S2_ADDR) as *mut u64;
    let e2 = read_volatile(l2.add(((ipa >> 21) & 0x1FF) as usize));
    if e2 & 0b11 != 0b11 {
        return;
    }
    let l3 = (e2 & S2_ADDR) as *mut u64;
    write_volatile(l3.add(((ipa >> 12) & 0x1FF) as usize), 0);
    asm!("dsb ishst", "tlbi vmalls12e1is", "dsb ish", "isb");
}

/// Put one previously unmapped page back into the identity map (a page descriptor again), so the guest's next access goes straight to the hardware. Used when a trapped access cannot be emulated from its syndrome.
unsafe fn stage2_remap(ipa: u64) {
    let s2 = (&raw mut STAGE2) as *mut u64;
    let e1 = read_volatile(s2.add((ipa >> 30) as usize));
    if e1 & 0b11 != 0b11 {
        return;
    }
    let l2 = (e1 & S2_ADDR) as *mut u64;
    let e2 = read_volatile(l2.add(((ipa >> 21) & 0x1FF) as usize));
    if e2 & 0b11 != 0b11 {
        return;
    }
    let l3 = (e2 & S2_ADDR) as *mut u64;
    write_volatile(l3.add(((ipa >> 12) & 0x1FF) as usize), (ipa & !0xFFF) | S2_PAGE);
    asm!("dsb ishst", "tlbi vmalls12e1is", "dsb ish", "isb");
}

/// FERROS_HV_ORACLE_LATE (2026-11-15): the oracle's pages trapped only from `ORACLE_ARM_AFTER_MS` on, not from the hv's start.
/// akita's Android hard-locked a core 24 s into a boot with the ISP front end's 42 pages trapped from the start (its camera stack's boot probe, trapped access by access), and a capture wants only the camera open that comes a minute later.
/// The pages' tables are split at boot, before stage 2 is live (`stage2_base`), and left mapped; here each page's valid descriptor is made invalid on the live table and every TLB told, a change that needs no break-before-make.
/// Once, from the first trapped SMC past the time, on whichever core it is (the swap keeps a second core out); never on a boot the one-shot marker made skip the oracle.
static mut ORACLE_LATE_ON: bool = false;
static ORACLE_LATE_DONE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

unsafe fn oracle_late_arm(now: u64, freq: u64) {
    if !read_volatile(&raw const ORACLE_LATE_ON) || now / (freq / 1000) < ORACLE_ARM_AFTER_MS || ORACLE_LATE_DONE.swap(true, core::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let s2 = (&raw mut STAGE2) as *mut u64;
    let mut i = 0;
    while i < ORACLE_TARGETS.len() {
        let ipa = ORACLE_TARGETS[i];
        // WHY the table checks: `stage2_unmap` leaves a block whole when the table pools run out (take_l2, take_l3), and a block's address field read as a table would point the write into memory that is no table.
        let e1 = read_volatile(s2.add((ipa >> 30) as usize));
        if e1 & 0b11 == 0b11 {
            let e2 = read_volatile(((e1 & S2_ADDR) as *mut u64).add(((ipa >> 21) & 0x1FF) as usize));
            if e2 & 0b11 == 0b11 {
                write_volatile(((e2 & S2_ADDR) as *mut u64).add(((ipa >> 12) & 0x1FF) as usize), 0);
            }
        }
        i += 1;
    }
    asm!("dsb ishst", "tlbi vmalls12e1is", "dsb ish", "isb");
    let mut ht = [0u8; 16];
    pstore::log(&[b"\nferros hv: oracle pages trapped from t=", pstore::hex(now / (freq / 1000), &mut ht), b" ms (late)\n"]);
}

include!(concat!(env!("OUT_DIR"), "/snap_list.rs"));
include!(concat!(env!("OUT_DIR"), "/xplant_list.rs"));
static mut XP_LINES: u32 = 0;
static mut XP_DONE: bool = false;

/// Transplant (FERROS_HV_XPLANT): Linux's camera HAL advances the PDMA's descriptor index (+G#10) once per frame from its interrupt handler, so the stream of those writes is the pulse of a working pipeline. Log each one with its time (128 at most); at index G#100, sixteen frames in, apply XPLANT_LIST on top of the running pipeline. If the pulse goes on, the transplanted sequence leaves a working link-to-core path working; if it stops, the sequence breaks it.
unsafe fn xplant(idx: u64) {
    let (now, freq): (u64, u64);
    asm!("mrs {a}, cntpct_el0", "mrs {b}, cntfrq_el0", a = out(reg) now, b = out(reg) freq);
    let n = read_volatile(&raw const XP_LINES);
    if n < 128 {
        write_volatile(&raw mut XP_LINES, n + 1);
        // The pulse alone is not a frame: the HAL keeps advancing the PDMA with the link stopped (control run, 2026-10-21). So each line also carries the core's image write pointer (+G#124, four buffers G#800 apart under Linux) and buffer index (+G#49C), and two link 1 words that move per frame (+G#6A0, +G#678): frames are flowing only while those move.
        let r = |a: usize| read_volatile(a as *const u32) as u64;
        let (wp, bi, l6a0, l678) = (r(0x1C32_0124), r(0x1C32_049C), r(0x1C05_06A0), r(0x1C05_0678));
        let (mut hi, mut ht, mut h1, mut h2, mut h3, mut h4) = ([0u8; 16], [0u8; 16], [0u8; 16], [0u8; 16], [0u8; 16], [0u8; 16]);
        pstore::log(&[b"\nferros hv: XP pulse ", pstore::hex(idx, &mut hi), b" t ", pstore::hex(now / (freq / 1000), &mut ht), b" wp ", pstore::hex(wp, &mut h1), b" bi ", pstore::hex(bi, &mut h2), b" l6a0 ", pstore::hex(l6a0, &mut h3), b" l678 ", pstore::hex(l678, &mut h4), b"\n"]);
    }
    if idx != 0x100 || read_volatile(&raw const XP_DONE) {
        return;
    }
    write_volatile(&raw mut XP_DONE, true);
    let mut i = 0;
    while i < XPLANT_LIST.len() {
        let (a, v) = XPLANT_LIST[i];
        if a == 0 {
            let t: u64;
            asm!("mrs {t}, cntpct_el0", t = out(reg) t);
            loop {
                let u: u64;
                asm!("mrs {u}, cntpct_el0", u = out(reg) u);
                if u.wrapping_sub(t) * 1_000_000 / freq >= v {
                    break;
                }
            }
        } else {
            write_volatile(a as *mut u32, v as u32);
        }
        i += 1;
    }
    asm!("dsb sy");
    let mut hn = [0u8; 16];
    pstore::log(&[b"\nferros hv: XP transplant applied, ", pstore::hex(XPLANT_LIST.len() as u64, &mut hn), b" entries\n"]);
}
static mut SNAPS: u32 = 0;

/// Live-state snapshot (FERROS_HV_SNAPSHOT): when the camera stack advances the PDMA's descriptor index to G#100 (sixteen frames into a stream), read every register in SNAP_LIST and log it, `SN addr value`, zeros included so a missing line means a lost line. The list holds only registers known to exist (docs/oracle/CAMERA.md "snapshot"), since a read into a hole can stall the bus. First trigger only.
unsafe fn snapshot() {
    if read_volatile(&raw const SNAPS) != 0 {
        return;
    }
    write_volatile(&raw mut SNAPS, 1);
    let mut hn = [0u8; 16];
    pstore::log(&[b"\nferros hv: snapshot begin, ", pstore::hex(SNAP_LIST.len() as u64, &mut hn), b" registers\n"]);
    let mut i = 0;
    while i < SNAP_LIST.len() {
        let a = SNAP_LIST[i] as u64;
        let v = read_volatile(a as *const u32) as u64;
        let (mut ha, mut hv) = ([0u8; 16], [0u8; 16]);
        pstore::log(&[b"\nferros hv: SN ", pstore::hex(a, &mut ha), b" ", pstore::hex(v, &mut hv), b"\n"]);
        i += 1;
    }
    pstore::log(&[b"\nferros hv: snapshot end\n"]);
}

/// The ISP front end's PDMA is a command engine: the camera stack writes a list of register settings into memory and the PDMA applies them, buffer addresses included, so those settings never appear as CPU writes the oracle can trap. When the oracle sees the CPU start the PDMA (`FERROS_HV_PDMA_DUMP=1`), the hv reads the command list itself: base IOVA (PDMA G#04) and count (G#0C) from the PDMA's registers, translated through whichever ISP front-end SYSMMU context maps it (samsung-iommu: per-context CTRL G#8000 bit 0, page-table base G#800C as PA >> 12, stride G#1000; first level 4096 × 1 MiB, section type 2 or second-level pointer type 1, second level 256 × 4 KiB, large page type 1 or small type 2, physical addresses stored >> 4), dumped as hex lines. First two starts only.
const PDMA: usize = 0x1C39_0000;
// Only s0: reading s1's per-context registers hung the core during a camera open (2026-10-19), most likely an idle port with its clock gated; Linux reads a SYSMMU only while its master runs.
const ISPFE_SYSMMUS: [usize; 1] = [0x1C11_0000];
static mut PDMA_DUMPS: u32 = 0;
static GNSS_TRAPS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// FERROS_HV_SPI_PIO: 0 before the tree patch ran, else one more than the properties it renamed.
static SPI_PIO_DONE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// FERROS_HV_GNSS_DUMP (komodo, 2026-12-27): the first 2 KiB of the CP's GNSS_FW region (cp_rmem + G#80_0000 = G#EAC0_0000) into the log, as 8-byte words in memory order, each printed as the number it reads as.
/// gnssd copies kepler.bin there and then its chip configuration over the start, so once the core runs the region begins with the configuration gnssd built for this board, which nothing else on the device holds.
/// Called on trapped accesses to the GNSS SPI port (the oracle's page for such a build), since the port is first touched only after the core is loaded and started.
unsafe fn gnss_dump() {
    let n = GNSS_TRAPS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    // Eight dumps, at the first trap and at each power of two from G#40 on: the ring loses bytes when other cores write to it (docs/oracle: capture integrity), so a row is taken only where dumps agree.
    if n != 0 && !(n.is_power_of_two() && (0x40..=0x1000).contains(&n)) {
        return;
    }
    const GNSS_FW: usize = 0xEAC0_0000;
    for row in 0..(1usize << 6) {
        let at = GNSS_FW + row * 32;
        let (mut h, mut a, mut b, mut c, mut d) = ([0u8; 16], [0u8; 16], [0u8; 16], [0u8; 16], [0u8; 16]);
        let w = |k: usize| read_volatile((at + k * 8) as *const u64);
        pstore::log(&[b"\nferros hv: GNSS_FW ", pstore::hex((row * 32) as u64, &mut h), b": ", pstore::hex(w(0), &mut a), b" ", pstore::hex(w(1), &mut b), b" ", pstore::hex(w(2), &mut c), b" ", pstore::hex(w(3), &mut d), b"\n"]);
    }
}

/// Physical addresses the walk may read: husky's DRAM (G#8000_0000 upward, below G#C_0000_0000). A table or target outside it is refused: a read into a hole or a register block can hang the core (the first version of this dump did, reading context registers that do not exist).
fn in_dram(pa: u64) -> bool {
    (0x8000_0000..if cfg!(hv_akita) { 0xA_0000_0000 } else { 0xC_0000_0000 }).contains(&pa)
}

/// Translate one IOVA through a SYSMMU page table rooted at `flpt` (physical); None if unmapped or if any step leaves DRAM.
unsafe fn sysmmu_walk(flpt: u64, iova: u64) -> Option<u64> {
    let a1 = flpt + (iova >> 20) * 4;
    if !in_dram(a1) {
        return None;
    }
    let e1 = read_volatile(a1 as *const u32) as u64;
    let pa = match e1 & 7 {
        2 => ((e1 & !0xFFFF) << 4) | (iova & 0xF_FFFF),
        1 => {
            let a2 = ((e1 & !0x3F) << 4) + ((iova & 0xF_FFFF) >> 12) * 4;
            if !in_dram(a2) {
                return None;
            }
            let e2 = read_volatile(a2 as *const u32) as u64;
            match e2 & 3 {
                1 => ((e2 & !0xFFF) << 4) | (iova & 0xFFFF),
                2 => ((e2 & !0xFF) << 4) | (iova & 0xFFF),
                _ => return None,
            }
        }
        _ => return None,
    };
    if in_dram(pa) { Some(pa) } else { None }
}

unsafe fn pdma_dump() {
    if read_volatile(&raw const PDMA_DUMPS) >= 6 {
        return;
    }
    write_volatile(&raw mut PDMA_DUMPS, read_volatile(&raw const PDMA_DUMPS) + 1);
    let (mut h0, mut h1, mut h2) = ([0u8; 16], [0u8; 16], [0u8; 16]);
    pstore::log(&[b"\nferros hv: PDMA dump step: reading PDMA base/count\n"]);
    let iova = read_volatile((PDMA + 0x04) as *const u32) as u64;
    let count = read_volatile((PDMA + 0x0C) as *const u32) as u64;
    pstore::log(&[b"\nferros hv: PDMA dump step: iova ", pstore::hex(iova, &mut h0), b" count ", pstore::hex(count, &mut h1), b"\n"]);
    // Find a context that maps the first page.
    let mut root = None;
    'search: for &mmu in ISPFE_SYSMMUS.iter() {
        // Only the contexts this SYSMMU has (NUM_CONTEXT G#100, low 5 bits; as ferros's USB path reads it).
        pstore::log(&[b"\nferros hv: PDMA dump step: sysmmu ", pstore::hex(mmu as u64, &mut h2), b" NUM_CONTEXT\n"]);
        let nvm = ((read_volatile((mmu + 0x100) as *const u32) & 0x1F) as usize).clamp(1, 8);
        pstore::log(&[b"\nferros hv: PDMA dump step: contexts ", pstore::hex(nvm as u64, &mut h2), b"\n"]);
        for vid in 0..nvm {
            let ctrl = read_volatile((mmu + 0x8000 + vid * 0x1000) as *const u32);
            // REG_MMU_CONTEXT0_CFG_FLPT_BASE_VM (samsung-iommu-v9.h): G#8404 per VM (stride G#1000), the table address >> 12. The first try read G#800C and saw 0.
            let base = (read_volatile((mmu + 0x8404 + vid * 0x1000) as *const u32) & 0xFF_FFFF) as u64;
            let flpt = base << 12;
            {
                let e1 = if in_dram(flpt + (iova >> 20) * 4) { read_volatile((flpt + (iova >> 20) * 4) as *const u32) as u64 } else { 0xDEAD };
                let (mut a, mut b, mut c) = ([0u8; 16], [0u8; 16], [0u8; 16]);
                pstore::log(&[b"\nferros hv: PDMA dump step: vid ", &[b'0' + vid as u8], b" ctrl ", pstore::hex(ctrl as u64, &mut a), b" flpt ", pstore::hex(flpt, &mut b), b" lv1 ", pstore::hex(e1, &mut c), b"\n"]);
            }
            if ctrl & 1 == 0 || base == 0 || !in_dram(flpt) {
                continue;
            }
            if sysmmu_walk(flpt, iova).is_some() {
                root = Some((mmu, vid, flpt));
                break 'search;
            }
        }
    }
    let Some((mmu, vid, flpt)) = root else {
        pstore::log(&[b"\nferros hv: PDMA start, iova ", pstore::hex(iova, &mut h0), b" count ", pstore::hex(count, &mut h1), b" -- no ISPFE SYSMMU context maps it\n"]);
        return;
    };
    pstore::log(&[b"\nferros hv: PDMA start, iova ", pstore::hex(iova, &mut h0), b" count ", pstore::hex(count, &mut h1), b" via sysmmu ", pstore::hex(((mmu as u64) << 4) | vid as u64, &mut h2), b"\n"]);
    // count entries of 8 bytes (two words) assumed; at most 16 KiB.
    let bytes = (count * 8).min(16 * 1024);
    let mut off = 0u64;
    while off < bytes {
        let Some(pa) = sysmmu_walk(flpt, iova + off) else {
            pstore::log(&[b"\nferros hv: PDMA unmapped at +", pstore::hex(off, &mut h0), b"\n"]);
            break;
        };
        // One line of 8 words.
        let mut words = [[0u8; 16]; 8];
        let mut line_parts: [&[u8]; 18] = [b""; 18];
        line_parts[0] = b"\nferros hv: PDMA +";
        let mut ho = [0u8; 16];
        line_parts[1] = pstore::hex(off, &mut ho);
        // The HAL writes the list through Linux's cacheable mapping and the hv reads with its MMU off (Device, uncached): push the line out to DRAM first, or the read sees stale memory (first working walk, 2026-10-20: almost all zeros). DC CIVAC with the MMU off takes the physical address.
        asm!("dc civac, {a}", "dsb sy", a = in(reg) pa & !63);
        let mut w = 0;
        while w < 8 {
            let v = read_volatile((pa + w as u64 * 4) as *const u32) as u64;
            pstore::hex(v, &mut words[w]);
            w += 1;
        }
        for w in 0..8 {
            line_parts[2 + w * 2] = b" ";
            line_parts[3 + w * 2] = &words[w][8..16];
        }
        pstore::log(&line_parts);
        off += 32;
    }
    pstore::log(&[b"\n"]);
    // The list turned out to be a ring of 16-byte descriptors {flags G#C003, buffer IOVA, 0, length} (2026-10-20). The first descriptor's buffer is the front end's register-write list (headers G#nnnn_0002 = n address/value pairs, G#nnnn_4001 = n values from one address): dump all of it.
    let mut d = 0u64;
    while d < bytes {
        let Some(pa) = sysmmu_walk(flpt, iova + d) else { return };
        asm!("dc civac, {a}", "dsb sy", a = in(reg) pa & !63);
        if read_volatile(pa as *const u32) == 0xC003 {
            let buf = read_volatile((pa + 4) as *const u32) as u64;
            let len = read_volatile((pa + 12) as *const u32) as u64;
            pstore::log(&[b"\nferros hv: PDMA buffer ", pstore::hex(buf, &mut h0), b" length ", pstore::hex(len, &mut h1), b"\n"]);
            let mut o = 0u64;
            while o < len.min(8192) {
                let Some(bp) = sysmmu_walk(flpt, buf + o) else {
                    pstore::log(&[b"\nferros hv: PDMA buffer unmapped\n"]);
                    return;
                };
                asm!("dc civac, {a}", "dsb sy", a = in(reg) bp & !63);
                let mut ws = [[0u8; 16]; 8];
                let mut parts: [&[u8]; 18] = [b""; 18];
                parts[0] = b"\nferros hv: PDMA buf +";
                let mut ho2 = [0u8; 16];
                parts[1] = pstore::hex(o, &mut ho2);
                for w in 0..8 {
                    pstore::hex(read_volatile((bp + w as u64 * 4) as *const u32) as u64, &mut ws[w]);
                }
                for w in 0..8 {
                    parts[2 + w * 2] = b" ";
                    parts[3 + w * 2] = &ws[w][8..16];
                }
                pstore::log(&parts);
                o += 32;
            }
            // Second pass over the list: each block-load record (opcode 9: {IOVA, 0, length, register}) gets its source dumped, as "PDMA load <register> +<off> words".
            let word = |i: u64| -> Option<u32> {
                let p = sysmmu_walk(flpt, buf + i * 4)?;
                asm!("dc civac, {a}", "dsb sy", a = in(reg) p & !63);
                Some(read_volatile(p as *const u32))
            };
            let mut i = 0u64;
            while i * 4 < len {
                let Some(h) = word(i) else { return };
                let n = (h >> 14) as u64;
                if h & 0x3FFF == 9 && n == 4 {
                    let (Some(src), Some(sz), Some(reg)) = (word(i + 1), word(i + 3), word(i + 4)) else { return };
                    let mut o = 0u64;
                    while o < (sz as u64).min(0x2000) {
                        let Some(sp) = sysmmu_walk(flpt, src as u64 + o) else { break };
                        asm!("dc civac, {a}", "dsb sy", a = in(reg) sp & !63);
                        let mut ws = [[0u8; 16]; 8];
                        let mut parts: [&[u8]; 20] = [b""; 20];
                        let (mut hr, mut ho3) = ([0u8; 16], [0u8; 16]);
                        parts[0] = b"\nferros hv: PDMA load ";
                        parts[1] = pstore::hex(reg as u64, &mut hr);
                        parts[2] = b" +";
                        parts[3] = pstore::hex(o, &mut ho3);
                        for w in 0..8 {
                            pstore::hex(read_volatile((sp + w as u64 * 4) as *const u32) as u64, &mut ws[w]);
                        }
                        for w in 0..8 {
                            parts[4 + w * 2] = b" ";
                            parts[5 + w * 2] = &ws[w][8..16];
                        }
                        pstore::log(&parts);
                        o += 32;
                    }
                }
                if n == 0 && h == 0 {
                    break;
                }
                i += 1 + n;
            }
            return;
        }
        d += 4;
    }
}

/// Build the shared stage-2 table once (the primary boots and enables it before any secondary is started, so the flag needs no lock), unmap the oracle's targets into it, and return its base for VTTBR_EL2. Secondaries call this too and get the finished table.
/// The jump's freeze: every level-1 entry invalid, the table cleaned to DRAM (the walkers read it write-back cacheable, the hv writes it with its MMU off), and every EL1&0 translation dropped on every core. From the next instruction, everything Linux does traps here.
unsafe fn stage2_freeze() {
    let s2 = (&raw mut STAGE2) as *mut u64;
    for i in 0..1024 {
        write_volatile(s2.add(i), 0);
    }
    let mut a = s2 as u64;
    while a < s2 as u64 + 1024 * 8 {
        asm!("dc civac, {a}", a = in(reg) a);
        a += 64;
    }
    asm!("dsb sy", "tlbi alle1is", "dsb sy", "isb");
}

unsafe fn stage2_base() -> u64 {
    let s2 = (&raw mut STAGE2) as *mut u64;
    if !read_volatile(&raw const S2_READY) {
        for i in 0..1024u64 {
            write_volatile(s2.add(i as usize), (i << 30) | S2_BLOCK);
        }
        // What Android may never write, before any other target takes a table (`stage2_protect`).
        stage2_protect();
        // One shot per cold start: a capture is read back through a warm reset (sysrq crash) into the next boot, and with the PCIe ch0 pages trapped that next boot hung in the root-complex probe every time and overwrote the capture (2026-10-19). The capture boot leaves a marker in the hv's report page, which survives a warm reset as pstore does; the boot that finds it traps nothing and clears it.
        let oneshot = (REPORT + 0xFF00) as *mut u64;
        let skip = cfg!(hv_oracle) && read_volatile(oneshot) == ORACLE_ONESHOT;
        write_volatile(oneshot, if cfg!(hv_oracle) && !skip { ORACLE_ONESHOT } else { 0 });
        if skip {
            pstore::log(&[b"\nferros hv: oracle skipped this boot (the previous boot was a capture)\n"]);
        }
        if cfg!(hv_oracle) && !skip {
            let mut i = 0;
            while i < ORACLE_TARGETS.len() {
                stage2_unmap(ORACLE_TARGETS[i]);
                // A late oracle (FERROS_HV_ORACLE_LATE) splits the page's tables now, while stage 2 is not yet live, and leaves the page mapped until `oracle_late_arm`.
                if cfg!(hv_oracle_late) {
                    stage2_remap(ORACLE_TARGETS[i]);
                }
                i += 1;
            }
            if cfg!(hv_oracle_late) {
                write_volatile(&raw mut ORACLE_LATE_ON, true);
            }
        }
        if cfg!(hv_ufs) {
            ufs_arm();
        }
        asm!("dsb sy", "tlbi alle1", "dsb sy", "isb");
        write_volatile(&raw mut S2_READY, true);
    }
    s2 as u64
}

/// One compact line per trapped oracle access, capped so a touch burst cannot flood the ring. Read from the next boot's /sys/fs/pstore/console-ramoops-0, the way every other hv line is.
static mut ORACLE_LAST_T: u64 = 0;
static mut ORACLE_ARMED: bool = false;
static mut ORACLE_LOGGED: u64 = 0;
/// The last logged access (pa, value, write<<8 | bytes) and how many identical ones followed it unlogged: a driver's status poll is the same read returning the same value thousands of times, and logging each one ate the whole cap on the camera bus (2026-10-19). A run is written as one `rep N` line when it ends; the decoder replays it.
static mut ORACLE_PREV: [u64; 3] = [u64::MAX; 3];
static mut ORACLE_REP: u64 = 0;
/// The I2C target the controller last selected (its ADDR word, +G#70), for `ORACLE_I2C_TARGET`. One controller is trapped per capture and Linux's I2C core runs one transfer on it at a time, so one word serves.
static mut ORACLE_I2C_NOW: u64 = 0;
/// Census mode: two bits per oracle target page (first read, first write), each set when that access is logged.
static mut ORACLE_SEEN: [u64; (2 * ORACLE_TARGETS.len()).div_ceil(64)] = [0; (2 * ORACLE_TARGETS.len()).div_ceil(64)];

fn oracle_log(pa: u64, write: bool, bytes: u8, val: u64) {
    unsafe {
        let (now, freq): (u64, u64);
        asm!("mrs {a}, cntpct_el0", "mrs {b}, cntfrq_el0", a = out(reg) now, b = out(reg) freq);
        let last = read_volatile(&raw const ORACLE_LAST_T);
        write_volatile(&raw mut ORACLE_LAST_T, now);
        let mut q = 0;
        while q < ORACLE_QUIET.len() {
            if ORACLE_QUIET[q] == pa {
                return;
            }
            q += 1;
        }
        // One sensor's transfers alone (FERROS_HV_ORACLE_I2C_TARGET, build.rs): the target its last ADDR write selected, and only the accesses that carry a transfer.
        if ORACLE_I2C_TARGET != 0 {
            let off = pa & 0xFFF;
            if write && off == 0x70 {
                write_volatile(&raw mut ORACLE_I2C_NOW, (val >> 10) & 0x7F);
            }
            let carries = matches!((off, write), (0x70, true) | (0x44, true) | (0x34, true) | (0x38, false));
            if !carries || read_volatile(&raw const ORACLE_I2C_NOW) != ORACLE_I2C_TARGET {
                return;
            }
        }
        if !read_volatile(&raw const ORACLE_ARMED) {
            // Arm on the first access when there is no gap, or on the first access after the pages have been quiet for the gap; never before ORACLE_ARM_AFTER_MS.
            if now / (freq / 1000) >= ORACLE_ARM_AFTER_MS && (ORACLE_ARM_GAP_S == 0 || (last != 0 && now.wrapping_sub(last) > ORACLE_ARM_GAP_S * freq)) {
                write_volatile(&raw mut ORACLE_ARMED, true);
                let mut ht = [0u8; 16];
                pstore::log(&[b"\nferros hv: oracle armed at t=", pstore::hex(now / (freq / 1000), &mut ht), b" ms\n"]);
            } else {
                return;
            }
        }
        if ORACLE_CENSUS {
            // First read and first write per page only: binary search the sorted target list, two bits per target. Once a page's first write is logged the page goes back to the guest, so a census can span thousands of pages (the whole ISP, 2026-10-21) without trapping every access a streaming camera makes; a page only ever read stays trapped.
            let page = pa & !0xFFF;
            let (mut lo, mut hi) = (0usize, ORACLE_TARGETS.len());
            while lo < hi {
                let mid = (lo + hi) / 2;
                if ORACLE_TARGETS[mid] < page { lo = mid + 1 } else { hi = mid }
            }
            if lo < ORACLE_TARGETS.len() && ORACLE_TARGETS[lo] == page {
                let seen = &raw mut ORACLE_SEEN;
                let i = lo * 2 + write as usize;
                let (w, b) = (i / 64, i % 64);
                if (*seen)[w] & (1 << b) != 0 {
                    return;
                }
                (*seen)[w] |= 1 << b;
                if write {
                    stage2_remap(pa);
                }
            }
        }
        let meta = ((write as u64) << 8) | bytes as u64;
        let prev = &raw mut ORACLE_PREV;
        if (*prev)[0] == pa && (*prev)[1] == val && (*prev)[2] == meta {
            write_volatile(&raw mut ORACLE_REP, read_volatile(&raw const ORACLE_REP) + 1);
            return;
        }
        let n = read_volatile(&raw const ORACLE_LOGGED);
        if n >= ORACLE_CAP {
            return;
        }
        // The tree patch's result said again with the oracle's first line: the gate's own lines are long gone from the ring by the time it is read.
        if cfg!(hv_spi_pio) && n == 0 {
            let mut hk = [0u8; 16];
            pstore::log(&[b"\nferros hv: GNSS SPI dma-mode properties renamed, plus one: ", pstore::hex(SPI_PIO_DONE.load(core::sync::atomic::Ordering::Relaxed) as u64, &mut hk), b"\n"]);
        }
        let rep = read_volatile(&raw const ORACLE_REP);
        if rep > 0 {
            let mut hr = [0u8; 16];
            pstore::log(&[b"\nferros hv: S2 rep ", pstore::hex(rep, &mut hr), b"\n"]);
            write_volatile(&raw mut ORACLE_REP, 0);
        }
        (*prev) = [pa, val, meta];
        write_volatile(&raw mut ORACLE_LOGGED, n + 1);
    }
    let (mut hp, mut hv) = ([0u8; 16], [0u8; 16]);
    pstore::log(&[
        b"\nferros hv: S2 ",
        pstore::hex(pa, &mut hp),
        if write { b" W" } else { b" R" },
        &[b'0' + bytes],
        b" ",
        pstore::hex(val, &mut hv),
        b"\n",
    ]);
}

/// Where each core should go after the hv brings it up: the entry and context Linux passed to PSCI, by core index.
static mut RESUME: [[u64; 2]; 16] = [[0; 2]; 16];
/// Per-core counts: resumes through `_secondary`, SMCs trapped. Written by one core each, read for the log.
static mut RESUMES: [u64; 16] = [0; 16];
static mut SMCS: [u64; 16] = [0; 16];
/// The distinct SMC function IDs seen (first occurrence logged with its arguments), 32 slots.
static mut FIDS: [u64; 32] = [0; 32];
/// Per core: the last trapped SMC's function ID and the counter value at the last trap; the counter value of the last stats line (core-shared, racy, fine).
static mut LAST_FID: [u64; 16] = [0; 16];
/// Per core: the last trapped SMC's x1 and x2 (for PRIV_REG G#8200_0504: the register and the value or option), shown at the jump: a core frozen between Android's PMU write and its CPU_SUSPEND may come to ferros armed to power down at its next WFI (the theory behind the 2026-11-03 jumps that lost the X3 and workers).
static mut LAST_ARGS: [[u64; 2]; 16] = [[0; 2]; 16];
static mut LAST_T: [u64; 16] = [0; 16];
static mut STATS_T: u64 = 0;

/// Once a second, from whichever core traps next: a line per core into the pstore ring — traps, resumes, last SMC, milliseconds since its last trap. The timeline a freeze leaves behind: the core that falls silent first and its last words.
fn stats_tick(now: u64, freq: u64) {
    // An oracle capture owns the console ring: the stats line written from another core can land on top of a trapped access's line (both append with a plain read-modify-write), and captures must be byte-exact (2026-10-19: seven bytes of a 6528-byte sensor upload lost that way).
    if cfg!(hv_oracle) {
        return;
    }
    unsafe {
        let last = read_volatile(&raw const STATS_T);
        if now.wrapping_sub(last) < freq {
            return;
        }
        write_volatile(&raw mut STATS_T, now);
        let mut line = [0u8; 9 * 44];
        for c in 0..9 {
            let (mut h1, mut h2, mut h3) = ([0u8; 16], [0u8; 16], [0u8; 16]);
            let smcs = read_volatile(&raw const SMCS[c]);
            let res = read_volatile(&raw const RESUMES[c]);
            let fid = read_volatile(&raw const LAST_FID[c]);
            let lt = read_volatile(&raw const LAST_T[c]);
            let ago_ms = if lt == 0 { 0xFFFF_FFFF } else { now.wrapping_sub(lt) / (freq / 1000) };
            pstore::hex((smcs << 32) | (res & 0xFFFF_FFFF), &mut h1);
            pstore::hex(fid, &mut h2);
            pstore::hex(ago_ms, &mut h3);
            let o = c * 44;
            line[o] = b' ';
            line[o + 1] = b'0' + c as u8;
            line[o + 2] = b':';
            line[o + 3..o + 19].copy_from_slice(&h1);
            line[o + 19] = b'/';
            line[o + 20..o + 28].copy_from_slice(&h2[8..16]);
            line[o + 28] = b'/';
            line[o + 29..o + 37].copy_from_slice(&h3[8..16]);
            // The window column went with the native-SMC window (removed 2026-10-19): the stride stays 44 bytes and these trailing bytes are a fixed marker, so the per-core record and the silent-core detector (ms-since-last-trap, above) are unchanged.
            line[o + 37] = b'-';
            line[o + 38..o + 44].copy_from_slice(b"------");
        }
        let mut hn = [0u8; 16];
        pstore::hex(now / (freq / 1000), &mut hn);
        // The display's two S2MPUs: CTRL0, the per-VID protection enable as it reads back, and FAULT_STATUS — a denied DMA in stall mode would hold DECON's frame forever, which is what the compositor's unreleased retire fence looked like (2026-10-17 21:20). Read only when this core's last SMC was a DQE histogram call (the display driver is touching the DQE, so the domain is on): a read into a powered-down block hangs the core, and the first version of this, reading on every tick, did exactly that during early boot and burned slot a's retries (21:27–22:17).
        let mut s2 = [0u8; 3 * 40];
        // The display domain is on when any core issued a DQE histogram call within the last second; the GPU domain is on when the PMU's G3D_STATUS (read through EL3, as ferros's kernel reads the PMU) says so — the GPU's S2MPU (G3D) is then read too: Mahere's first frames stop the whole SoC with nothing in the kernel log, the shape of a DMA master stalled by its S2MPU (2026-10-19).
        // No S2MPU readback at all any more: the display domain is off more often than the histogram gate assumed (the display driver keeps issuing those calls and EL3 answers error 3 while the domain is down), and a read into the powered-down block came back as an asynchronous SError on whichever core trapped next — the bootloader decoded it as "BOOKER CPU8 to DPUF0" (2026-10-19). Every SError-class freeze dates from the build that added the readback.
        let dpu_on = false;
        let mut g3d_status: u64 = 0;
        if !cfg!(hv_no_pmu_read) {
        asm!("smc #0", inout("x0") 0x8200_0504u64 => g3d_status, inout("x1") 0x1546_1A84u64 => _, inout("x2") 0u64 => _, inout("x3") 0u64 => _,
            out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _, out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
        }
        let g3d_on = g3d_status & 1 == 1 && g3d_status < 0x1_0000;
        for (k, base) in [0x1987_0000usize, 0x19C7_0000, 0x1EE7_0000].iter().enumerate() {
            let on = if k < 2 { dpu_on } else { g3d_on };
            if !on {
                let o = k * 40;
                s2[o..o + 40].copy_from_slice(if k < 2 { b" dpu?  --------/--------/--------       " } else { b" g3d?  --------/--------/--------       " });
                continue;
            }
            let (mut a, mut b, mut c) = ([0u8; 16], [0u8; 16], [0u8; 16]);
            pstore::hex(read_volatile(*base as *const u32) as u64, &mut a);
            pstore::hex(read_volatile((*base + 0x50) as *const u32) as u64, &mut b);
            pstore::hex(read_volatile((*base + 0x2000) as *const u32) as u64, &mut c);
            let o = k * 40;
            s2[o..o + 6].copy_from_slice(match k { 0 => b" dpuf0", 1 => b" dpuf1", _ => b" g3d  " });
            s2[o + 6] = b' ';
            s2[o + 7..o + 15].copy_from_slice(&a[8..16]);
            s2[o + 15] = b'/';
            s2[o + 16..o + 24].copy_from_slice(&b[8..16]);
            s2[o + 24] = b'/';
            s2[o + 25..o + 33].copy_from_slice(&c[8..16]);
            s2[o + 33..o + 40].copy_from_slice(b"       ");
        }
        pstore::log(&[b"\nferros hv stats t=", &hn[6..16], b" ms;", &line, b" s2mpu", &s2, b"\n"]);
    }
}

fn me_core() -> u64 {
    let m: u64;
    unsafe { asm!("mrs {v}, mpidr_el1", v = out(reg) m) };
    m >> 8
}


/// EL2 as the guest should find it. Called on every core before its first eret.
unsafe fn configure_el2() {
    // The hv's own instruction fetches are cacheable with SCTLR_EL2.I set even with its MMU off (data stays Device); without it every trap executes a few hundred instructions straight from DRAM, tens of microseconds with interrupts masked under GPU memory traffic.
    let sctlr2: u64;
    asm!("mrs {v}, sctlr_el2", v = out(reg) sctlr2);
    asm!("msr sctlr_el2, {v}", "ic iallu", "dsb sy", "isb", v = in(reg) sctlr2 | (1 << 12));
    // Vectors first, so anything below that traps lands in `unexpected` with its ESR instead of in whatever VBAR_EL2 held. Sub-stage crumbs at +G#70 name the register being written (the first flash, 2026-10-17, stopped between A2 and A3 with no vector installed).
    let vbar = hv_vectors as *const () as u64;
    asm!("msr vbar_el2, {v}", "isb", v = in(reg) vbar);
    report(0x70, 0xB0);
    // RW (EL1 is AArch64) | TSC (SMC traps here) | APK + API (pointer authentication keys and instructions untrapped) | ATA (MTE tag accesses untrapped where implemented). VM = 0: no stage 2 yet. IMO/FMO/AMO = 0: interrupts go to EL1 directly. E2H = 0, TGE = 0.
    // (Bits 52..55 are TOCU / EnSCXT / TTLBIS / TTLBOS — setting them "for PBHA" on 2026-10-19 trapped the kernel's TLB invalidations into the skip path and slot a stopped booting. The page-table hardware-use bits are gated elsewhere; left alone.)
    let hcr: u64 = (1 << 31) | (1 << 19) | (1 << 40) | (1 << 41) | if cfg!(hv_no_ata) { 0 } else { 1 << 56 };
    // The ISB matters: without it the CPTR_EL2 write below used the E2H = 1 register layout the core was still in (measured 2026-10-17: ZEN read as 0, the ZCR_EL2 write trapped with EC G#19).
    asm!("msr hcr_el2, {h}", "isb", h = in(reg) hcr);
    report(0x70, 0xB1);
    // CPTR_EL2 (E2H = 0 layout): RES1 bits with TFP (10) and TZ (8) clear, so FP/SIMD and SVE run at EL1 untrapped; TAM (30) clear for the activity monitors.
    asm!("msr cptr_el2, {v}", "isb", v = in(reg) 0x32FFu64);
    report(0x70, 0xB2);
    // SVE present: let EL1 use the full vector length.
    let pfr0: u64;
    asm!("mrs {v}, id_aa64pfr0_el1", v = out(reg) pfr0);
    if (pfr0 >> 32) & 0xF != 0 {
        asm!("msr s3_4_c1_c2_0, {v}", v = in(reg) 0xFu64); // ZCR_EL2
    }
    report(0x70, 0xB3);
    // MDCR_EL2: every PMU counter visible to EL1 (HPMN = PMCR_EL0.N), the SPE buffer (E2PB) and trace buffer (E2TB) owned by EL1, no debug traps.
    let pmcr: u64;
    asm!("mrs {v}, pmcr_el0", v = out(reg) pmcr);
    let mdcr: u64 = ((pmcr >> 11) & 0x1F) | (3 << 12) | (3 << 24);
    asm!("msr mdcr_el2, {v}", v = in(reg) mdcr);
    report(0x70, 0xB4);
    // Timers: EL1 reads the physical counter and owns the physical timer; no virtual offset.
    asm!("msr cnthctl_el2, {v}", v = in(reg) 3u64);
    asm!("msr cntvoff_el2, {v}", v = in(reg) 0u64);
    report(0x70, 0xB5);
    // GICv3: system-register interface at EL2, and EL1 allowed to enable its own (ICC_SRE_EL2.Enable); no virtual CPU interface.
    // ICC_SRE_EL2 as Linux's init_el2 writes it: SRE | Enable, the bypass-disable bits left clear (an earlier 0xF set DIB/DFB too).
    asm!("msr s3_4_c12_c9_5, {v}", v = in(reg) 0x9u64); // ICC_SRE_EL2
    asm!("isb");
    // The EL2 physical timer is UNKNOWN at reset and after every power-down; nothing at EL2 uses it, so it is off (a kernel at EL2 would own it).
    asm!("msr cnthp_ctl_el2, xzr", "isb");
    report(0x70, 0xB6);
    asm!("msr s3_4_c12_c11_0, {v}", v = in(reg) 0u64); // ICH_HCR_EL2
    report(0x70, 0xB7);
    // The guest sees the real core.
    let midr: u64;
    let mpidr: u64;
    asm!("mrs {a}, midr_el1", "mrs {b}, mpidr_el1", a = out(reg) midr, b = out(reg) mpidr);
    asm!("msr vpidr_el2, {a}", "msr vmpidr_el2, {b}", a = in(reg) midr, b = in(reg) mpidr);
    asm!("msr hstr_el2, {v}", v = in(reg) 0u64);
    // What Linux's own init_el2 zeroes and the hv did not (2026-10-17): registers that are UNKNOWN at reset and again after every core power-down, each able to change EL1's behaviour per core — fine-grained traps (HFGRTR/HFGWTR/HFGITR/HDFGRTR/HDFGWTR/HAFGRTR_EL2), HCRX_EL2 (FEAT_HCX: instruction enables and extra traps), MPAM2_EL2 and MPAMHCR_EL2 (partition IDs and MPAM traps), PMSCR_EL2 (statistical profiling at EL2), TRFCR_EL2 (trace filter). Guarded by the ID registers.
    let (mmfr0, mmfr1, pfr0, dfr0): (u64, u64, u64, u64);
    asm!("mrs {a}, id_aa64mmfr0_el1", "mrs {b}, id_aa64mmfr1_el1", "mrs {c}, id_aa64pfr0_el1", "mrs {d}, id_aa64dfr0_el1", a = out(reg) mmfr0, b = out(reg) mmfr1, c = out(reg) pfr0, d = out(reg) dfr0);
    if (mmfr0 >> 56) & 0xF != 0 {
        asm!("msr s3_4_c1_c1_4, xzr", "msr s3_4_c1_c1_5, xzr", "msr s3_4_c1_c1_6, xzr", "msr s3_4_c3_c1_4, xzr", "msr s3_4_c3_c1_5, xzr");
        if (pfr0 >> 44) & 0xF != 0 {
            asm!("msr s3_4_c3_c1_6, xzr"); // HAFGRTR_EL2, AMU present
        }
    }
    if (mmfr1 >> 40) & 0xF != 0 {
        asm!("msr s3_4_c1_c2_2, xzr"); // HCRX_EL2
    }
    if (pfr0 >> 40) & 0xF != 0 {
        asm!("msr s3_4_c10_c5_0, xzr", "msr s3_4_c10_c4_0, xzr"); // MPAM2_EL2, MPAMHCR_EL2
    }
    if (dfr0 >> 32) & 0xF != 0 {
        asm!("msr s3_4_c9_c9_0, xzr"); // PMSCR_EL2
    }
    if (dfr0 >> 40) & 0xF != 0 {
        asm!("msr s3_4_c1_c2_1, xzr"); // TRFCR_EL2
    }
    asm!("isb");
    report(0x70, 0xBA);
    // The VMID. With EL2 present, every EL1&0 TLB entry is tagged with VTTBR_EL2.VMID even while stage 2 is off, and VTTBR_EL2 is UNKNOWN at reset — a different value per core, and again after every power-down. Linux's broadcast TLB invalidations (VMALLE1IS and friends) only reach entries with the issuing core's VMID, so without one fixed VMID the other cores keep stale translations: the load-dependent, minutes-later hangs of 2026-10-17, worst under GPU mapping churn. VMID 0 everywhere, and the EL1 TLB flushed on the way in.
    // The flush is local: this core's EL1 TLB is empty on a first boot and after a power-down anyway, and a broadcast (ALLE1IS) on every resume of nine cores would be a DVM storm.
    // VTCR_EL2: T0SZ 24 (40-bit IPA), SL0 1 (start at level 1), IRGN/ORGN write-back, SH inner, TG0 4 KiB, PS 40-bit, RES1 bit 31.
    // Stage 2 always (owner, 2026-11-21): without it nothing keeps Linux from the ONCE page or the hv itself (`stage2_protect`), so Android could leave the word that starts it again. FERROS_HV_STAGE2 is kept as a name only.
    let vttbr = stage2_base();
    asm!("msr vttbr_el2, {v}", "msr vtcr_el2, {t}", "isb", "tlbi alle1", "dsb nsh", "isb", v = in(reg) vttbr, t = in(reg) 0x8000_0000u64 | (24 << 0) | (1 << 6) | (3 << 8) | (3 << 10) | (3 << 12) | (2 << 16));
    {
        let hcr: u64;
        asm!("mrs {h}, hcr_el2", h = out(reg) hcr);
        asm!("msr hcr_el2, {h}", "isb", h = in(reg) hcr | 1); // VM
    }
    report(0x70, 0xB8);
    // ACTLR_EL2 gates EL1 access to the core's implementation-defined registers (CPUECTLR_EL1, CPUACTLR_EL1, CPUPWRCTLR_EL1 and friends on Cortex-A/X cores); a kernel that ran at EL2 never met the gate. All permission bits on (RES0 bits ignore the write); the value found is kept at +G#78 for the record.
    let actlr: u64;
    asm!("mrs {v}, actlr_el2", v = out(reg) actlr);
    report(0x78, actlr);
    if !cfg!(hv_actlr_keep) {
        asm!("msr actlr_el2, {v}", "isb", v = in(reg) 0xFFFF_FFFFu64);
    }
    // EL1 starts with its MMU off, little-endian, as a kernel entry requires.
    // SCTLR_EL1 as Linux's init_el2 hands it to EL1 (INIT_SCTLR_EL1_MMU_OFF): RES1 plus the pointer-authentication enables EnIA/EnIB/EnDA/EnDB.
    asm!("msr sctlr_el1, {v}", v = in(reg) 0x30D0_0800u64 | (1 << 31) | (1 << 30) | (1 << 27) | (1 << 13));
    asm!("isb");
    report(0x70, 0xB9);
}

unsafe extern "C" {
    fn hv_vectors();
    fn _secondary();
    fn _hvcore();
    fn _ferros_go();
}

/// EL1h with every interrupt masked, as a kernel expects at entry.
const SPSR_EL1H_MASKED: u64 = 0x3C5;

unsafe fn eret_to(entry: u64, x0: u64, paint: bool) -> ! {
    if paint {
        stage(STAGE_ERET);
    }
    asm!(
        "msr elr_el2, {e}",
        "msr spsr_el2, {s}",
        "mov x1, xzr",
        "mov x2, xzr",
        "mov x3, xzr",
        "dsb sy",
        "isb",
        "eret",
        e = in(reg) entry,
        s = in(reg) SPSR_EL1H_MASKED,
        in("x0") x0,
        options(noreturn)
    );
}

#[unsafe(no_mangle)]
extern "C" fn hv_primary(dtb: u64) -> ! {
    unsafe {
        write_volatile(0xFD60_0FD8 as *mut u64, 0xE3);
        asm!("dc civac, {a}", "dsb sy", a = in(reg) 0xFD60_0FD8u64);
        write_volatile(REPORT as *mut u64, 0x4645_5252_4F53_5F48); // "FERROS_H"
    }
    stage(STAGE_ENTERED);
    chord::arm();
    chord::early_to_fastboot_if_held();
    trail(0xB1);
    report(0x48, 0);
    report(0x50, 0);
    report(0x80, 0);
    report(0x88, 0);
    report(0xA0, 0);
    for core in 0..16 {
        report(0x100 + core * 16, 0);
        report(0x108 + core * 16, 0);
        report(0x200 + core * 8, 0);
    }
    // The boot gate (gate.rs): with a ferros image packed in this boot image, ask before Linux runs; ABL has already done everything Android needs, including the secure world's boot state.
    trail(0xB2);
    if gate::ask(dtb as usize) == gate::Choice::Ferros {
        trail(0xBF);
        pstore::log(&[b"\nferros hv: gate -- ferros\n"]);
        // Kept for ferros's own restart (power + volume up inside ferros, the cable's reboot), as the Android path keeps them for the jump.
        // On every build since 2026-12-11, where it was FERROS_HV_CORE builds alone: a restart is a jump to the seed (ONE-VAULT.md decision 9), the packed image is the seed, and the kernel has nowhere else to find one.
        // The keep is three copies into the hv's own reservation and one record, before the gate starts anything; nothing of the hv's core (its interrupts, its counters' clearing, Linux's device tree) is in it.
        hvcore::keep_for_restart(dtb as usize);
        gate::start_ferros(dtb);
    }
    // Android, from either slot: it lives on slot a, so the slot suffix ABL wrote into bootconfig becomes _a (gate.rs).
    // Logged before the rewrite as well as after, so a rewrite that never returns still leaves its mark in pstore (2026-10-28: three slot-b attempts left nothing).
    // What the jump to ferros needs and Linux will reuse: the packed image, ABL's device tree and its bootconfig, kept in the hv's reservation (before the slot-suffix rewrite, so ferros reads the slot that booted).
    trail(0xB3);
    if cfg!(hv_core) {
        hvcore::save_for_jump(dtb as usize);
    }
    trail(0xB4);
    pstore::log(&[b"\nferros hv: gate -- android, rewriting the slot suffix\n"]);
    pstore::log(&[if gate::android_from_slot_a(dtb as usize) { b"ferros hv: gate -- slot suffix rewritten to _a\n" as &[u8] } else { b"ferros hv: gate -- slot suffix left as it was\n" }]);
    trail(0xB5);
    let new_dtb = match fdt::patch(dtb as usize, DTB_COPY as usize, DTB_COPY_MAX) {
        Some(len) => {
            if cfg!(hv_core) {
                // The keys go to the hv's core only when Linux has been pointed at the proxies for all three; otherwise Linux keeps the real lines and the hv core never starts.
                let n = fdt::retarget_keys(DTB_COPY as usize, &hvcore::DT_SPIS);
                hvcore::retargeted(n);
                pstore::log(&[if n == 3 { b"\nferros hv: hvcore -- keys retargeted to the proxy SPIs\n" as &[u8] } else { b"\nferros hv: hvcore -- key cells not found, hv core stays off\n" }]);
                // Core 3 is the hv's while its core runs, so Linux has a possible CPU it can never start. Google's gs_perf_mon creates a perf counter on every possible CPU at probe, fails on core 3 (ENODEV), frees its per-CPU table and leaves its CPU-hotplug callback registered; the first CPU taken down (every system suspend: "Disabling non-boot CPUs") then locks a mutex in freed memory and spins until the soft-lockup panic (the deep-sleep hang, pstore 2026-11-03: cpuhp/1 in gs_perf_mon_cpuhp_down from 622 s to the panic at 668 s). The probe already failed, so nothing reads it; keeping the driver from probing at all removes the dangling callback with it. Both the compatible and the node name go: the driver's match table has no sentinel entry, so the match walks past it into the bytes after (its own name string, by the look of it) and matched the node by name with the compatible alone renamed (2026-11-03, the first try).
                if n == 3 {
                    let k = fdt::rename_compatible(DTB_COPY as usize, b"google,gs_perf_mon", b"ferros,gs_perf_mon") + fdt::rename_node(DTB_COPY as usize, b"gs_perf_mon", b"ferros_perf");
                    pstore::log(&[if k == 2 { b"ferros hv: hvcore -- gs_perf_mon kept from probing (core 3 is the hv's)\n" as &[u8] } else { b"ferros hv: hvcore -- gs_perf_mon compatible not found\n" }]);
                }
            }
            // FERROS_HV_SPI_PIO (komodo, 2026-12-27): Linux's GNSS port (spi_21) kept off its DMA engine (spi-s3c64xx.c reads `dma-mode`; without it every transfer goes thru the FIFO in 64-byte pieces), so the oracle's trap of the port's page sees every byte sent, not only the packets of 64 bytes and under.
            // That node's property alone, given a name the tree already holds and the driver does not read (`no-map`; komodo's tree has no `model`): with the name changed for every port, Linux fell on a null pointer A#6.8 s into its boot.
            if cfg!(hv_spi_pio) {
                let k = fdt::retarget_prop(DTB_COPY as usize, b"spi@111E0000", b"dma-mode", b"no-map");
                SPI_PIO_DONE.store(k + 1, core::sync::atomic::Ordering::Relaxed);
                pstore::log(&[if k == 1 { b"\nferros hv: the GNSS SPI port on its FIFO (dma-mode renamed in its node)\n" as &[u8] } else { b"\nferros hv: the GNSS SPI port's dma-mode not found\n" }]);
            }
            // Linux's pmsg ring kept out of the ONCE page, which is read-only to Linux (`stage2_protect`).
            let mut h = [0u8; 16];
            pstore::log(&match fdt::shrink_pmsg(DTB_COPY as usize, ONCE_PAGE) {
                Some(n) => [b"\nferros hv: pmsg ends at the ONCE page, its size now " as &[u8], pstore::hex(n, &mut h), b"\n"],
                None => [b"\nferros hv: pmsg not shrunk (no ramoops node of the layout measured); the ONCE page stays read-only" as &[u8], b"", b"\n"],
            });
            unsafe {
                let mut a = DTB_COPY;
                while a < DTB_COPY + len as u64 {
                    asm!("dc civac, {a}", a = in(reg) a);
                    a += 64;
                }
                asm!("dsb sy");
            }
            stage(STAGE_DTB_DONE);
            DTB_COPY
        }
        None => {
            // Without the reservation Linux would allocate over the hv; better to stop here where the crumb says why.
            stage(STAGE_DTB_FAILED);
            loop {
                unsafe { asm!("wfe") };
            }
        }
    };
    unsafe {
        if cfg!(hv_linux_at_el2) {
            // The memory-map-only variant: Linux gets EL2 as from ABL (HCR_EL2 reset, SCTLR_EL2 off) and the hv is never entered again. Only the reservation and the DTB copy remain in effect.
            pstore::log(&[b"\nferros hv: handing Linux EL2 (memory-map test variant)\n"]);
            asm!("msr hcr_el2, {h}", "isb", h = in(reg) (1u64 << 31));
            stage(STAGE_ERET);
            asm!("msr elr_el2, {e}", "msr spsr_el2, {s}", "mov x1, xzr", "mov x2, xzr", "mov x3, xzr", "dsb sy", "isb", "eret",
                e = in(reg) LINUX_ENTRY, s = in(reg) 0x3C9u64, in("x0") new_dtb, options(noreturn));
        }
        configure_el2();
        stage(STAGE_EL2_DONE);
        let mut h = [0u8; 16];
        let actlr = read_volatile((REPORT + 0x78) as *const u64);
        pstore::log(&[b"\nferros hv: EL2 up, Linux at EL1; build ", env!("HV_BUILD_TAG").as_bytes(), b"; ACTLR_EL2 was ", pstore::hex(actlr, &mut h), b"\n"]);
        eret_to(LINUX_ENTRY, new_dtb, true);
    }
}

#[unsafe(no_mangle)]
extern "C" fn hv_secondary(ctx: u64) -> ! {
    // A core the jump woke from idle: off, not back into Linux.
    if cfg!(hv_core) && hvcore::freezing() {
        hvcore::park();
    }
    let mpidr: u64;
    unsafe { asm!("mrs {v}, mpidr_el1", v = out(reg) mpidr) };
    let idx = ((mpidr >> 8) & 0xF) as usize;
    let (entry, saved_ctx) = unsafe { (RESUME[idx][0], RESUME[idx][1]) };
    if cfg!(hv_lean_resume) {
        // The wake path stripped to what EL1 needs: no chord poll, no counters, no log, no ACTLR write, no TLB flush — the bisection variant for the resume path (2026-10-17).
        unsafe {
            let vbar = hv_vectors as *const () as u64;
            asm!("msr vbar_el2, {v}", "isb", v = in(reg) vbar);
            asm!("msr hcr_el2, {h}", "isb", h = in(reg) (1u64 << 31) | (1 << 19) | (1 << 40) | (1 << 41) | (1 << 56));
            asm!("msr cptr_el2, {v}", "isb", v = in(reg) 0x32FFu64);
            let pmcr: u64;
            asm!("mrs {v}, pmcr_el0", v = out(reg) pmcr);
            asm!("msr mdcr_el2, {v}", v = in(reg) ((pmcr >> 11) & 0x1F) | (3 << 12) | (3 << 24));
            asm!("msr cnthctl_el2, {v}", "msr cntvoff_el2, xzr", v = in(reg) 3u64);
            asm!("msr s3_4_c12_c9_5, {v}", "isb", "msr s3_4_c12_c11_0, xzr", v = in(reg) 0xFu64);
            let (midr, mp): (u64, u64);
            asm!("mrs {a}, midr_el1", "mrs {b}, mpidr_el1", a = out(reg) midr, b = out(reg) mp);
            asm!("msr vpidr_el2, {a}", "msr vmpidr_el2, {b}", "msr hstr_el2, xzr", "msr vttbr_el2, xzr", a = in(reg) midr, b = in(reg) mp);
            asm!("msr sctlr_el1, {v}", "isb", v = in(reg) 0x30D0_0800u64);
            if entry == 0 {
                loop {
                    asm!("wfe");
                }
            }
            asm!("msr elr_el2, {e}", "msr spsr_el2, {s}", "mov x1, xzr", "mov x2, xzr", "mov x3, xzr", "dsb sy", "isb", "eret",
                e = in(reg) entry, s = in(reg) SPSR_EL1H_MASKED, in("x0") if ctx != 0 { ctx } else { saved_ctx }, options(noreturn));
        }
    }
    if chord::held() {
        chord::power_off();
    }
    unsafe {
        configure_el2();
        if entry == 0 {
            // A wake with nothing to resume to: EL3 started this core at the hv without a CPU_ON / CPU_SUSPEND having passed through (or the record was lost). Say so and park rather than eret to 0.
            let mut h = [0u8; 16];
            pstore::log(&[b"\nferros hv: core ", &[b'0' + idx as u8], b" woke with NO resume entry, ctx ", pstore::hex(ctx, &mut h), b" -- parked\n"]);
            stage(STAGE_UNEXPECTED_TRAP);
            loop {
                asm!("wfe");
            }
        }
        write_volatile(&raw mut RESUMES[idx], read_volatile(&raw const RESUMES[idx]) + 1);
        if read_volatile(&raw const SUSP_PENDING) {
            write_volatile(&raw mut SUSP_PENDING, false);
            susp(5, 1, true);
            susp(6, ticks(), false);
            susp(7, idx as u64, false);
        }
        // First time through for this core after Linux is up: one line, so the log shows resume reaching the hv at all.
        let seen = (REPORT + 0x200 + idx * 8) as *mut u64;
        if read_volatile(seen) < 2 {
            write_volatile(seen, read_volatile(seen) + 1);
            let (mut h1, mut h2) = ([0u8; 16], [0u8; 16]);
            pstore::log(&[b"\nferros hv: core ", &[b'0' + idx as u8], b" up via hv, entry ", pstore::hex(entry, &mut h1), b" ctx ", pstore::hex(ctx, &mut h2), b"\n"]);
        }
        // CPU_ON hands the context in x0; a resume from CPU_SUSPEND / SYSTEM_SUSPEND does too. Prefer what EL3 gave us, fall back to the recorded one.
        eret_to(entry, if ctx != 0 { ctx } else { saved_ctx }, false);
    }
}

const PSCI_CPU_SUSPEND: u64 = 0xC400_0001;
const PSCI_CPU_ON: u64 = 0xC400_0003;
const PSCI_SYSTEM_SUSPEND: u64 = 0xC400_000E;
const PSCI_CPU_SUSPEND_32: u64 = 0x8400_0001;
/// Exynos EL3: save / restore a power domain's TrustZone state (TZPC group, S2MPU) around its power cycle (exynos-pd_el3.c).
const SMC_CMD_PREPARE_PD_ONOFF: u64 = 0x8200_0410;
const PSCI_CPU_ON_32: u64 = 0x8400_0003;
const PSCI_DENIED: u64 = -3i64 as u64;

/// The trapped synchronous exception from EL1. `frame` holds x0..x17 (then x18, x30) as the guest left them; results go back through it.
/// The first stage-2 faults outside the UFS page are recorded whole around the handling (`s2_record`, `s2_record_after`).
#[unsafe(no_mangle)]
extern "C" fn hv_sync(frame: &mut [u64; 32]) {
    let esr: u64;
    unsafe { asm!("mrs {v}, esr_el2", v = out(reg) esr) };
    // Not while the jump freezes Linux: every core then faults on its next instruction and goes off.
    let rec = (esr >> 26) & 0x3F == 0x24 && !(cfg!(hv_core) && hvcore::freezing()) && s2_record(esr, frame);
    trap(frame);
    if rec {
        s2_record_after();
    }
}

fn trap(frame: &mut [u64; 32]) {
    // The jump to ferros has taken stage 2 away: whatever brought this core here (the fault on its next instruction, or an SMC already in flight), it goes off.
    if cfg!(hv_core) && hvcore::freezing() {
        hvcore::park();
    }
    if chord::held() {
        chord::power_off();
    }
    let esr: u64;
    unsafe { asm!("mrs {v}, esr_el2", v = out(reg) esr) };
    let ec = (esr >> 26) & 0x3F;
    // The inert-hv experiment: with all secondaries up, this core stops trapping SMCs for good (Android must keep deep idle off: a power-down wake would land in Linux at EL2).
    if cfg!(hv_tsc_off_after_boot) && ec == 0x17 && unsafe { read_volatile((REPORT + 0x50) as *const u64) } >= 8 {
        unsafe {
            let hcr: u64;
            asm!("mrs {h}, hcr_el2", h = out(reg) hcr);
            asm!("msr hcr_el2, {h}", "isb", h = in(reg) hcr & !(1 << 19));
        }
        bump(0x98);
        // This SMC still has to happen: forward it as the trapped one it is.
        forward_smc(frame);
        unsafe {
            let elr: u64;
            asm!("mrs {v}, elr_el2", v = out(reg) elr);
            asm!("msr elr_el2, {v}", v = in(reg) elr + 4);
        }
        return;
    }
    match ec {
        0x17 => {
            // SMC from AArch64 EL1. ELR points at the SMC itself for this class; step over it.
            bump(0x48);
            let fid = frame[0];
            let me = unsafe {
                let m: u64;
                asm!("mrs {v}, mpidr_el1", v = out(reg) m);
                m
            };
            let core = ((me >> 8) & 0xF) as usize;
            unsafe {
                write_volatile(&raw mut SMCS[core], read_volatile(&raw const SMCS[core]) + 1);
                let (now, freq): (u64, u64);
                asm!("mrs {a}, cntpct_el0", "mrs {b}, cntfrq_el0", a = out(reg) now, b = out(reg) freq);
                write_volatile(&raw mut LAST_FID[core], fid);
                write_volatile(&raw mut LAST_ARGS[core], [frame[1], frame[2]]);
                write_volatile(&raw mut LAST_T[core], now);
                stats_tick(now, freq);
                if cfg!(hv_oracle_late) {
                    oracle_late_arm(now, freq);
                }
            }
            // The hv's own core is not Linux's to start: refused (PSCI DENIED, Linux logs the CPU as failed to boot and carries on with eight). Any other CPU_ON is the moment Linux's distributor is set up (boot, and every resume from system suspend), so the hv core is started there if it is not running.
            if cfg!(hv_core) && (fid == PSCI_CPU_ON || fid == PSCI_CPU_ON_32) && hvcore::enabled() {
                hvcore::ensure_running();
                if frame[1] & 0xFF_FFFF == hvcore::MPIDR {
                    hvcore::refused();
                    frame[0] = PSCI_DENIED;
                    unsafe {
                        let elr: u64;
                        asm!("mrs {v}, elr_el2", v = out(reg) elr);
                        asm!("msr elr_el2, {v}", v = in(reg) elr + 4);
                    }
                    return;
                }
            }
            // komodo's capture builds: Linux's reset (PSCI SYSTEM_RESET, SYSTEM_RESET2) is done by the watchdogs, the reboot mode Linux stamped left as it is, so the ring with the oracle's lines is still there at the next start (`chord::watchdog_reset`).
            if cfg!(hv_komodo) && cfg!(hv_oracle) && (fid == 0x8400_0009 || fid == 0xC400_0012) {
                chord::watchdog_reset(b"\nferros hv: Linux asked for a reset -- by the watchdogs, the ring kept\n", false);
            }
            // Every trapped SMC is forwarded to EL3 from here and the guest resumed past it. The three PSCI calls that carry a re-entry point have it rewritten to `_secondary`; everything else passes through untouched. (The native-SMC re-execution window, breakpoint-stepped from EL1, was removed 2026-10-19: it existed to chase a caller-EL theory that the memory-corruption root cause disproved, and plain forwarding from EL2 booted Android before the window was ever written.)
            match fid {
                SMC_CMD_PREPARE_PD_ONOFF => {
                    bump(0x90);
                }
                PSCI_CPU_ON | PSCI_CPU_ON_32 => {
                    bump(0x50);
                    let idx = ((frame[1] >> 8) & 0xF) as usize;
                    unsafe {
                        RESUME[idx] = [frame[2], frame[3]];
                        asm!("dc civac, {a}", "dsb sy", a = in(reg) (&raw const RESUME[idx]) as u64);
                    }
                    frame[2] = _secondary as *const () as u64;
                }
                PSCI_CPU_SUSPEND | PSCI_CPU_SUSPEND_32 => {
                    susp(8, 1, true);
                    susp(9, core as u64, false);
                    susp(10, frame[1], false);
                    susp(11, ticks(), false);
                    unsafe {
                        RESUME[core] = [frame[2], frame[3]];
                        asm!("dc civac, {a}", "dsb sy", a = in(reg) (&raw const RESUME[core]) as u64);
                    }
                    frame[2] = _secondary as *const () as u64;
                }
                PSCI_SYSTEM_SUSPEND => {
                    susp(1, 1, true);
                    susp(2, ticks(), false);
                    unsafe { write_volatile(&raw mut SUSP_PENDING, true) };
                    // PSCI refuses a system suspend while another core is on: the hv core switches itself off first and is started again at the CPU_ONs of the resume.
                    if cfg!(hv_core) && hvcore::enabled() {
                        hvcore::stop();
                        susp(3, unsafe { read_volatile(0xFD60_0D48 as *const u64) }, false);
                    }
                    unsafe {
                        RESUME[core] = [frame[1], frame[2]];
                        asm!("dc civac, {a}", "dsb sy", a = in(reg) (&raw const RESUME[core]) as u64);
                    }
                    frame[1] = _secondary as *const () as u64;
                }
                _ => {}
            }
            let args = [frame[0], frame[1], frame[2], frame[3]];
            forward_smc(frame);
            // A system suspend that returns failed (on success the core comes back through _secondary instead).
            if args[0] == PSCI_SYSTEM_SUSPEND {
                susp(4, frame[0], false);
            }
            if cfg!(hv_oracle_smc) {
                oracle_smc(args, frame[0], frame[1]);
            }
            unsafe {
                let elr: u64;
                asm!("mrs {v}, elr_el2", v = out(reg) elr);
                asm!("msr elr_el2, {v}", v = in(reg) elr + 4);
            }
        }
        0x24 => {
            // The address, resolved thru stage 1 for a permission fault (`fault_pa`); unknown: the instruction runs again, ELR untouched.
            let Some(pa) = fault_pa(esr) else {
                bump(0xE8);
                return;
            };
            // A write to the ONCE page, or any access to the hv's own memory (`stage2_protect`): refused, never emulated or handed back.
            if protected(pa) {
                refuse(esr, pa, frame);
                return;
            }
            // Stage-2 data abort from EL1&0: an access to a page the oracle unmapped. The hv runs at EL2, which is not under stage 2, so it performs the real access against the device register, hands the guest the result, logs it, and steps past the instruction. Only the single-register syndrome form (ISV = 1, what readl/writel compile to) is emulated; a pair or other ISV = 0 access is logged and skipped (the driver may miss it, but the hv does not guess).
            let isv = (esr >> 24) & 1;
            let wnr = (esr >> 6) & 1;
            let sas = ((esr >> 22) & 3) as u32;
            let sse = (esr >> 21) & 1;
            let srt = ((esr >> 16) & 0x1F) as usize;
            let sf = (esr >> 15) & 1;
            bump(0xB0);
            if isv == 1 {
                let bytes = 1u8 << sas;
                let logval;
                unsafe {
                    if wnr == 1 {
                        let v = if srt == 31 { 0 } else { frame[srt] };
                        // The UFS firewall's doorbell: the commands it starts, read before the device sees them.
                        let v = if cfg!(hv_ufs) && sas == 2 && pa == UFS_HCI + UTRLDBR {
                            ufs_doorbell(v as u32) as u64
                        } else if cfg!(hv_shadow) && sas == 2 && (pa == UFS_HCI + UTRLBA || pa == UFS_HCI + UTRLBAU) {
                            ufs_shadow_base(pa == UFS_HCI + UTRLBAU, v as u32) as u64
                        } else {
                            v
                        };
                        let ring_old = if cfg!(hv_modem_ring) && sas == 2 && (pa == MODEM_IPC + 0x18 || pa == MODEM_IPC + 0x24) { Some(read_volatile(pa as *const u32)) } else { None };
                        match sas {
                            0 => write_volatile(pa as *mut u8, v as u8),
                            1 => write_volatile(pa as *mut u16, v as u16),
                            2 => write_volatile(pa as *mut u32, v as u32),
                            _ => write_volatile(pa as *mut u64, v),
                        }
                        logval = v;
                        if let Some(o) = ring_old {
                            modem_ring(pa == MODEM_IPC + 0x18, o, v as u32);
                        }
                    } else {
                        // Shadow lists: completions copied back before any register is answered (Android reads the interrupt status and the doorbell before a result), and the list base answered as Android wrote it.
                        if cfg!(hv_shadow) && pa & !0xFFF == UFS_HCI {
                            ufs_sync();
                        }
                        let raw = if cfg!(hv_shadow) && sas == 2 && (pa == UFS_HCI + UTRLBA || pa == UFS_HCI + UTRLBAU) {
                            SH_ANDROID_UTRL[(pa == UFS_HCI + UTRLBAU) as usize] as u64
                        } else { match sas {
                            0 => read_volatile(pa as *const u8) as u64,
                            1 => read_volatile(pa as *const u16) as u64,
                            2 => read_volatile(pa as *const u32) as u64,
                            _ => read_volatile(pa as *const u64),
                        } };
                        let bits = 8u32 << sas;
                        let mut v = raw;
                        if sse == 1 && bits < 64 {
                            let sh = 64 - bits;
                            v = (((v << sh) as i64) >> sh) as u64;
                        }
                        if sf == 0 {
                            v &= 0xFFFF_FFFF;
                        }
                        if srt != 31 {
                            frame[srt] = v;
                        }
                        logval = v;
                    }
                }
                if cfg!(hv_ufs) && pa & !0xFFF == UFS_HCI {
                    ufs_stat(1, 1);
                } else {
                    oracle_log(pa, wnr == 1, bytes, logval);
                }
                // Only once the oracle is armed: the camera service starts the PDMA during boot too, and a dump that hangs there boot-loops the phone (2026-10-19).
                // Dumped at start (bit 0 set) and again at stop (0): the walk works since 2026-10-20 but the buffer reads all zeros at start, so it may be the PDMA's output rather than its input; the stop dump shows what the engine left there.
                // And mid-stream: the descriptor index (PDMA + G#10, +G#10 per frame) reaching G#100, while the lists are certainly still mapped (at stop the HAL had sometimes already unmapped them, 2026-10-20).
                if cfg!(hv_snapshot) && wnr == 1 && pa == PDMA as u64 + 0x10 && logval == 0x100 && unsafe { read_volatile(&raw const ORACLE_ARMED) } {
                    unsafe { snapshot() };
                }
                if cfg!(hv_xplant) && wnr == 1 && pa == PDMA as u64 + 0x10 && unsafe { read_volatile(&raw const ORACLE_ARMED) } {
                    unsafe { xplant(logval) };
                }
                // Mid-stream only (the descriptor index reaching G#100), one dump per session: the start dump read an empty ring and the stop dump raced the HAL unmapping its lists, and together they spent the dump budget on the first camera of a session that switches lenses (2026-10-22).
                if cfg!(hv_pdma_dump) && wnr == 1 && pa == PDMA as u64 + 0x10 && logval == 0x100 && unsafe { read_volatile(&raw const ORACLE_ARMED) } {
                    unsafe { pdma_dump() };
                }
                if cfg!(hv_gnss_dump) && pa >> 12 == 0x111E0 && unsafe { read_volatile(&raw const ORACLE_ARMED) } {
                    unsafe { gnss_dump() };
                }
                unsafe {
                    let elr: u64;
                    asm!("mrs {v}, elr_el2", v = out(reg) elr);
                    asm!("msr elr_el2, {v}", v = in(reg) elr + 4);
                }
            } else {
                // No syndrome (a load/store pair, or one with base writeback such as memcpy_fromio's post-increment loop): skipping it would leave the guest's pointer unadvanced and its copy loop spinning until the watchdog (the boot hangs of 2026-10-19 with the ISP front end trapped). Hand the page back to the guest and let the instruction run natively. Without FERROS_HV_ORACLE_STEP that page is no longer observed; with it, the guest is single-stepped over that one instruction (debug exceptions routed to EL2, interrupts masked for the step) and the page is trapped again at the step exception (EC G#32).
                unsafe {
                    stage2_remap(pa);
                    if cfg!(hv_oracle_step) {
                        step_over(pa);
                    }
                    bump(0xB8);
                    if read_volatile((REPORT + 0xB8) as *const u64) <= 32 {
                        let (elr, mut h0, mut h1, mut h2) = { let e: u64; asm!("mrs {v}, elr_el2", v = out(reg) e); (e, [0u8; 16], [0u8; 16], [0u8; 16]) };
                        pstore::log(&[b"\nferros hv: S2 no-syndrome access at ", pstore::hex(pa, &mut h0), b" from ", pstore::hex(elr, &mut h1), b" ESR ", pstore::hex(esr, &mut h2), b" -- page returned to the guest\n"]);
                    }
                }
            }
        }
        0x32 if cfg!(hv_oracle_step) => {
            // Software step from EL1: the no-syndrome instruction `step_over` let run against the remapped page has completed.
            unsafe { step_done() };
        }
        0x16 => {
            // HVC from EL1: nothing at EL2 answers calls yet. SMCCC NOT_SUPPORTED; ELR already points past the HVC. The first eight are logged: a driver expecting pKVM would show up here.
            bump(0x88);
            unsafe {
                let n = read_volatile((REPORT + 0x88) as *const u64);
                if n <= 8 {
                    let (mut h0, mut h1) = ([0u8; 16], [0u8; 16]);
                    pstore::log(&[b"\nferros hv: HVC ", pstore::hex(frame[0], &mut h0), b" x1 ", pstore::hex(frame[1], &mut h1), b" -- NOT_SUPPORTED\n"]);
                }
            }
            frame[0] = u64::MAX;
        }
        0x18 => {
            // A system register access EL2 traps (one the gates above did not open). Recorded once per core (+G#100 + core*16: ESR, ELR) and counted (+G#80), then skipped: a write is dropped, a read returns 0. Milestone 0 survives it; the record names the register for the gate to open.
            let (me, elr): (u64, u64);
            unsafe { asm!("mrs {a}, mpidr_el1", "mrs {b}, elr_el2", a = out(reg) me, b = out(reg) elr) };
            let core = ((me >> 8) & 0xF) as usize;
            unsafe {
                let slot = (REPORT + 0x100 + core * 16) as *mut u64;
                if read_volatile(slot) == 0 {
                    write_volatile(slot, esr);
                    write_volatile(slot.add(1), elr);
                    asm!("dc civac, {a}", "dsb sy", a = in(reg) slot as u64);
                    let (mut h1, mut h2) = ([0u8; 16], [0u8; 16]);
                    pstore::log(&[b"\nferros hv: sysreg trap, core ", &[b'0' + core as u8], b" ESR ", pstore::hex(esr, &mut h1), b" ELR ", pstore::hex(elr, &mut h2), b" -- skipped\n"]);
                }
            }
            bump(0x80);
            if esr & 1 != 0 {
                // Direction bit set: a read returns 0. Rt is ISS[9:5]; the frame is indexed by register number (x0..x30), 31 = XZR (discard).
                let rt = ((esr >> 5) & 0x1F) as usize;
                if rt != 31 {
                    frame[rt] = 0;
                }
            }
            unsafe { asm!("msr elr_el2, {v}", v = in(reg) elr + 4) };
        }
        _ => {
            let elr: u64;
            let far: u64;
            unsafe { asm!("mrs {a}, elr_el2", "mrs {b}, far_el2", a = out(reg) elr, b = out(reg) far) };
            hv_unexpected(esr, elr, far);
            loop {
                unsafe { asm!("wfe") };
            }
        }
    }
}

/// Issue the guest's SMC to EL3 with its arguments and bring every result register back.
/// Modem boot-channel trace (FERROS_HV_MODEM_RING, docs/oracle/MODEM-BOOT-RECON.md): with the IPC control page G#EA40_0000 trapped, the AP's write of the RAW TX head (IPC+G#18) brackets exactly one frame it just put in the TX ring (IPC+G#3000, G#1F_D000 bytes), and its write of the RAW RX tail (IPC+G#24) brackets the CP's frames it just consumed from the RX ring (IPC+G#20_0000, G#20_0000 bytes). Each is logged as `RING T|R <length> <old> <bytes>`: the first 48 bytes of a TX frame (its 12-byte header and the start of its payload, enough to find a chunk in an image file) and up to 128 bytes of RX. The shared memory is write-combine on Linux and Device to the hv, so both see the same bytes. Raw logs stay local: the boot channel can carry per-unit NV data.
const MODEM_IPC: u64 = 0xEA40_0000;
static mut MODEM_RING_LINES: u64 = 0;
fn modem_ring(tx: bool, old: u32, new: u32) {
    let (base, size, cap) = if tx { (MODEM_IPC + 0x3000, 0x1F_D000u32, 48u32) } else { (MODEM_IPC + 0x20_0000, 0x20_0000u32, 128u32) };
    if old >= size || new >= size {
        return;
    }
    unsafe {
        let n = read_volatile(&raw const MODEM_RING_LINES);
        if n >= 12000 {
            return;
        }
        write_volatile(&raw mut MODEM_RING_LINES, n + 1);
    }
    let len = (new + size - old) % size;
    let show = len.min(cap) as usize;
    let mut text = [0u8; 256];
    for i in 0..show {
        let b = unsafe { read_volatile((base + ((old as u64 + i as u64) % size as u64)) as *const u8) };
        let d = b"0123456789ABCDEF";
        text[2 * i] = d[(b >> 4) as usize];
        text[2 * i + 1] = d[(b & 15) as usize];
    }
    let (mut hl, mut ho) = ([0u8; 16], [0u8; 16]);
    pstore::log(&[if tx { b"\nferros hv: RING T " } else { b"\nferros hv: RING R " }, pstore::hex(len as u64, &mut hl), b" ", pstore::hex(old as u64, &mut ho), b" ", &text[..2 * show], b"\n"]);
}

/// SMC oracle (FERROS_HV_ORACLE_SMC): one line per forwarded non-PSCI SMC after ORACLE_ARM_AFTER_MS, `SMC fid x1 x2 x3 = r0 r1`, capped at ORACLE_SMC_CAP.
static mut ORACLE_SMCS: u64 = 0;
fn oracle_smc(a: [u64; 4], r0: u64, r1: u64) {
    if a[0] & 0xFFFF_FFE0 == 0x8400_0000 || a[0] & 0xFFFF_FFE0 == 0xC400_0000 {
        return;
    }
    // CPU idle reads the cluster power status through the priv-reg call thousands of times a boot (PMU G#1546_0860..G#1546_0880, measured 2026-10-19): not logged.
    if a[0] == 0x8200_0504 && a[2] == 0 && a[1] & !0xFF == 0x1546_0800 {
        return;
    }
    unsafe {
        let (now, freq): (u64, u64);
        asm!("mrs {a}, cntpct_el0", "mrs {b}, cntfrq_el0", a = out(reg) now, b = out(reg) freq);
        if now / (freq / 1000) < ORACLE_ARM_AFTER_MS {
            return;
        }
        let n = read_volatile(&raw const ORACLE_SMCS);
        if n >= ORACLE_SMC_CAP {
            return;
        }
        write_volatile(&raw mut ORACLE_SMCS, n + 1);
    }
    let mut h = [[0u8; 16]; 6];
    let [h0, h1, h2, h3, h4, h5] = &mut h;
    pstore::log(&[b"\nferros hv: SMC ", pstore::hex(a[0], h0), b" ", pstore::hex(a[1], h1), b" ", pstore::hex(a[2], h2), b" ", pstore::hex(a[3], h3), b" = ", pstore::hex(r0, h4), b" ", pstore::hex(r1, h5), b"\n"]);
}

fn forward_smc(f: &mut [u64; 32]) {
    unsafe {
        asm!(
            "smc #0",
            inout("x0") f[0], inout("x1") f[1], inout("x2") f[2], inout("x3") f[3],
            inout("x4") f[4], inout("x5") f[5], inout("x6") f[6], inout("x7") f[7],
            inout("x8") f[8], inout("x9") f[9], inout("x10") f[10], inout("x11") f[11],
            inout("x12") f[12], inout("x13") f[13], inout("x14") f[14], inout("x15") f[15],
            inout("x16") f[16], inout("x17") f[17],
            options(nostack)
        );
    }
}

#[unsafe(no_mangle)]
extern "C" fn hv_unexpected(esr: u64, elr: u64, far: u64) {
    unsafe {
        write_volatile((STAGE_TRAIL - 0x10) as *mut u64, esr);
        write_volatile((STAGE_TRAIL - 0x8) as *mut u64, elr);
    }
    report(0x58, esr);
    report(0x60, elr);
    report(0x68, far);
    stage(STAGE_UNEXPECTED_TRAP);
    let (me, spsr): (u64, u64);
    unsafe { asm!("mrs {a}, mpidr_el1", "mrs {b}, spsr_el2", a = out(reg) me, b = out(reg) spsr) };
    let (mut h1, mut h2, mut h3, mut h4) = ([0u8; 16], [0u8; 16], [0u8; 16], [0u8; 16]);
    pstore::log(&[b"\nferros hv: UNEXPECTED trap, core ", &[b'0' + ((me >> 8) & 0xF) as u8], b" ESR ", pstore::hex(esr, &mut h1), b" ELR ", pstore::hex(elr, &mut h2), b" FAR ", pstore::hex(far, &mut h3), b" SPSR ", pstore::hex(spsr, &mut h4), b" -- core parked\n"]);
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    stage(STAGE_PANIC);
    loop {
        unsafe { asm!("wfe") };
    }
}

/// The stage painted onto ABL's splash, which is still on the panel when the hv runs: a band across the top of the layer DMA0 is scanning (base, stride and size read from its registers, translation off on this path so the base is physical). Needs no memory that survives a reset and no host: the owner reads it off the glass. Greys are the same whichever byte order the surface has; magenta and green survive a red/blue swap too.
mod splash {
    use core::ptr::{read_volatile, write_volatile};
    const DMA0: usize = 0x1990_0000;
    pub const BAND_ROWS: usize = 96;

    pub fn band(slot: usize, argb: u32) {
        unsafe {
            let base = read_volatile((DMA0 + 0x40) as *const u32) as usize;
            let stride = read_volatile((DMA0 + 0x10) as *const u32) as usize;
            let img = read_volatile((DMA0 + 0x1C) as *const u32);
            let (w, h) = ((img & 0xFFFF) as usize, (img >> 16) as usize);
            if base < 0x8000_0000 || stride == 0 || stride > 8192 || w == 0 || h < BAND_ROWS * (slot + 1) {
                return;
            }
            let top = slot * BAND_ROWS;
            for y in top..top + BAND_ROWS - 8 {
                let row = base + y * stride * 4;
                for x in 0..w {
                    write_volatile((row + x * 4) as *mut u32, argb);
                }
            }
            core::arch::asm!("dsb sy");
        }
    }
}

/// The kill chord at EL2: Vol Up + Vol Down held together, read off the always-on GPIO banks on every trap the hv takes (thousands a second while Linux runs, and continuously in any early-boot livelock), so no GIC work is needed yet; the GIC group-0 FIQ hook (HV.md M1) makes it instant to the microsecond. Action: power off, the killswitch proper. A fastboot variant (stamp the mode through EL3, fire the cluster watchdogs, ~20 s) was measured working on 2026-10-17 and dropped in favour of this; it lives in git history if the dev loop ever wants a gesture for it.
mod chord {
    use core::arch::asm;
    use core::ptr::{read_volatile, write_volatile};
    const ALIVE: usize = 0x154D_0000;
    const GPA4_DAT: usize = ALIVE + 0x84;
    const GPA6_DAT: usize = ALIVE + 0xA4;
    const VOL_DOWN_PIN: u32 = 1;
    const VOL_UP_PIN: u32 = 2;

    const GPA4_CON: usize = ALIVE + 0x80;
    const GPA6_CON: usize = ALIVE + 0xA0;
    const GPA4_PUD: usize = ALIVE + 0x88;
    const GPA6_PUD: usize = ALIVE + 0xA8;
    static mut HITS: u32 = 0;

    /// Both pins as pulled-up inputs, so DAT reads the key (ABL hands them over in a state where DAT read 0 — "pressed" — and the chord fired on the first trap, 2026-10-17). Linux reconfigures them as EINTs later and reads the same bits.
    pub fn arm() {
        unsafe {
            let set = |con: usize, pud: usize, pin: u32| {
                let c = read_volatile(con as *const u32) & !(0xF << (pin * 4));
                write_volatile(con as *mut u32, c);
                let p = (read_volatile(pud as *const u32) & !(0xF << (pin * 4))) | (0x3 << (pin * 4));
                write_volatile(pud as *mut u32, p);
            };
            set(GPA4_CON, GPA4_PUD, VOL_DOWN_PIN);
            set(GPA6_CON, GPA6_PUD, VOL_UP_PIN);
            asm!("dsb sy");
        }
    }

    /// Both keys down right now.
    pub fn held_now() -> bool {
        unsafe { read_volatile(GPA4_DAT as *const u32) & (1 << VOL_DOWN_PIN) == 0 && read_volatile(GPA6_DAT as *const u32) & (1 << VOL_UP_PIN) == 0 }
    }

    /// Both keys down on two consecutive polls (the polls are traps, so a few microseconds to milliseconds apart).
    pub fn held() -> bool {
        if cfg!(hv_no_chord_poll) {
            return false;
        }
        unsafe {
            let both = read_volatile(GPA4_DAT as *const u32) & (1 << VOL_DOWN_PIN) == 0 && read_volatile(GPA6_DAT as *const u32) & (1 << VOL_UP_PIN) == 0;
            let n = if both { read_volatile(&raw const HITS) + 1 } else { 0 };
            write_volatile(&raw mut HITS, n);
            n >= 2
        }
    }

    pub const DSS_HEADER: usize = 0xD810_0000;
    const WATCHDOGS: [usize; 2] = [0x1006_0000, 0x1007_0000];
    const SMC_CMD_PRIV_REG: u64 = 0x8200_0504;
    const PMU_REBOOT_CMD: u64 = 0x1546_0810;
    const REBOOT_MODE_BOOTLOADER: u64 = 0xFC;

    fn ms(n: u64) {
        unsafe {
            let (f, t0): (u64, u64);
            asm!("mrs {f}, cntfrq_el0", "mrs {t}, cntpct_el0", f = out(reg) f, t = out(reg) t0);
            loop {
                let t: u64;
                asm!("mrs {t}, cntpct_el0", t = out(reg) t);
                if t.wrapping_sub(t0) >= f / 1000 * n {
                    break;
                }
            }
        }
    }

    /// The dev escape: both volume keys held while the hv starts (before Linux) send the phone to fastboot (`to_fastboot`). A broken slot-a build otherwise retries forever (the slot is marked successful).
    pub fn early_to_fastboot_if_held() {
        // FERROS_HV_NO_EARLY_FASTBOOT=1: the escape off, for telling whether it is what sends a board to fastboot (akita, 2026-11-06).
        if cfg!(hv_no_early_fastboot) {
            return;
        }
        // The inputs can read "pressed" for a moment after a reset (watchdog reboots went to fastboot with nobody touching the phone, 2026-10-17 21:50): let the pull-ups settle, then demand both keys down on every one of 32 polls over a third of a second.
        ms(100);
        for _ in 0..32 {
            if !held_now() {
                return;
            }
            ms(10);
        }
        to_fastboot(b"\nferros hv: volume keys held at start -- fastboot\n");
    }

    /// The bootloader's fastboot, by the path measured to land there: the fastboot reboot mode stamped through EL3, the reset marked clean in the DSS header, the cluster watchdogs fired (~20 s). Never returns.
    pub fn to_fastboot(why: &[u8]) -> ! {
        watchdog_reset(why, true)
    }

    /// The reset alone, the reboot mode left as it stands when `stamp` is false: the reset marked clean in the DSS header and the cluster watchdogs fired. Never returns.
    /// komodo's capture builds answer Linux's own reset call with it (the SMC trap): measured on ferros there, a reset by the firmware loses the RAM log and one by the watchdogs keeps it, and the next start from the slot is ferros, which reads the ring (`ferros-bridge read FD3FF000 200000`).
    pub fn watchdog_reset(why: &[u8], stamp: bool) -> ! {
        super::pstore::log(&[why]);
        unsafe {
            write_volatile((DSS_HEADER + 0x300) as *mut u32, 0xCAFE);
            write_volatile((DSS_HEADER + 0x100) as *mut u32, 0);
            for cpu in 0..9 {
                write_volatile((DSS_HEADER + 0x500 + cpu * 4) as *mut u32, 0);
            }
            asm!("dsb sy");
            if stamp {
                asm!("smc #0", inout("x0") SMC_CMD_PRIV_REG => _, inout("x1") PMU_REBOOT_CMD => _, inout("x2") 1u64 => _, inout("x3") REBOOT_MODE_BOOTLOADER => _,
                    out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _, out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
            }
            for &wdt in &WATCHDOGS {
                write_volatile(wdt as *mut u32, 0);
                ms(1);
                write_volatile((wdt + 0x04) as *mut u32, 1);
                ms(1);
                write_volatile((wdt + 0x08) as *mut u32, 1);
                ms(1);
                write_volatile(wdt as *mut u32, (1 << 5) | (1 << 0));
                ms(1);
            }
        }
        loop {
            unsafe { asm!("wfe") };
        }
    }

    /// Never returns: PSCI SYSTEM_OFF, the PMIC cuts the rails. The owner's test (2026-10-17): "watch that second vol button go down and if the next frame ain't black cuz the power is gone, you did it wrong." No stamp, no watchdog, no fastboot; the dev's fastboot is adb's problem.
    pub fn power_off() -> ! {
        super::pstore::log(&[b"\nferros hv: kill chord -- SYSTEM_OFF\n"]);
        unsafe {
            asm!("dsb sy");
            asm!("smc #0", in("x0") 0x8400_0008u64);
        }
        loop {
            unsafe { asm!("wfe") };
        }
    }
}

/// Lines into Android's pstore console ring (ramoops at G#FD3F_F000, 2 MiB, `persistent_ram_buffer`: u32 sig "DBGC", u32 start, u32 size, then data). pstore saves the ring to /sys/fs/pstore/console-ramoops-0 on the next Android boot, so the hv's words land in the kernel log timeline — the only RAM measured to survive this phone's resets (2026-10-17: everything outside the bootloader's preserved regions reads as decayed cells after any reset, and the pmsg half of ramoops too). The kernel appends to the same ring with atomics; the hv's plain read-modify-write from EL2 can clip a kernel line now and then, which is acceptable for a few lines per boot.
mod pstore {
    use core::ptr::{read_volatile, write_volatile};
    const ZONE: usize = 0xFD3F_F000;
    const ZONE_SIZE: usize = 0x20_0000;
    const DATA: usize = ZONE + 12;
    const BUF: u32 = (ZONE_SIZE - 12) as u32;

    pub fn log(parts: &[&[u8]]) {
        unsafe {
            if read_volatile(ZONE as *const u32) != 0x4347_4244 {
                return;
            }
            let mut start = read_volatile((ZONE + 4) as *const u32);
            let mut size = read_volatile((ZONE + 8) as *const u32);
            for part in parts {
                for &b in part.iter() {
                    write_volatile((DATA + start as usize) as *mut u8, b);
                    start = if start + 1 >= BUF { 0 } else { start + 1 };
                    if size < BUF {
                        size += 1;
                    }
                }
            }
            write_volatile((ZONE + 4) as *mut u32, start);
            write_volatile((ZONE + 8) as *mut u32, size);
            core::arch::asm!("dsb sy");
        }
    }

    /// 16 hex digits.
    pub fn hex(v: u64, out: &mut [u8; 16]) -> &[u8] {
        for (k, c) in out.iter_mut().enumerate() {
            *c = b"0123456789ABCDEF"[((v >> (60 - 4 * k)) & 0xF) as usize];
        }
        out
    }
}

/// The one DTB edit milestone 0 needs: a `hv@b2000000 { reg = <0x0 0xb2000000 0x0 0x4000000>; no-map; };` child under `/reserved-memory`, written as a fresh copy of the tree at `dst`. Big-endian flattened tree, standard token stream; the strings "reg" and "no-map" are taken from the existing strings block (every reserved-memory tree has them).
mod fdt {
    use core::ptr::{read_volatile, write_volatile};

    const MAGIC: u32 = 0xD00D_FEED;
    const BEGIN_NODE: u32 = 1;
    const END_NODE: u32 = 2;
    const PROP: u32 = 3;
    const NOP: u32 = 4;
    const END: u32 = 9;

    fn rd32(p: usize) -> u32 {
        u32::from_be(unsafe { read_volatile(p as *const u32) })
    }
    fn rd8(p: usize) -> u8 {
        unsafe { read_volatile(p as *const u8) }
    }
    fn wr8(p: usize, v: u8) {
        unsafe { write_volatile(p as *mut u8, v) }
    }
    fn wr32(p: usize, v: u32) {
        for (k, b) in v.to_be_bytes().iter().enumerate() {
            wr8(p + k, *b);
        }
    }
    fn copy(dst: usize, src: usize, n: usize) {
        for k in 0..n {
            wr8(dst + k, rd8(src + k));
        }
    }
    fn name_eq(p: usize, s: &[u8]) -> bool {
        s.iter().enumerate().all(|(k, &c)| rd8(p + k) == c) && rd8(p + s.len()) == 0
    }
    /// Offset of `s` as a whole string in the strings block, if present.
    fn find_string(strings: usize, len: usize, s: &[u8]) -> Option<u32> {
        let mut off = 0usize;
        while off < len {
            if name_eq(strings + off, s) {
                return Some(off as u32);
            }
            while off < len && rd8(strings + off) != 0 {
                off += 1;
            }
            off += 1;
        }
        None
    }

    /// Returns the new tree's total size, or None when the tree is not what this expects (then nothing has been written that matters).
    pub fn patch(src: usize, dst: usize, dst_max: usize) -> Option<usize> {
        if rd32(src) != MAGIC {
            return None;
        }
        let total = rd32(src + 4) as usize;
        let off_struct = rd32(src + 8) as usize;
        let off_strings = rd32(src + 12) as usize;
        let size_strings = rd32(src + 32) as usize;
        let size_struct = rd32(src + 36) as usize;
        // The usual layout, which the rebuild below assumes: header, memory reservation map, structure, strings, nothing after.
        if off_struct + size_struct > off_strings || off_strings + size_strings > total {
            return None;
        }
        let reg_off = find_string(src + off_strings, size_strings, b"reg")?;
        let nomap_off = find_string(src + off_strings, size_strings, b"no-map")?;
        // Walk the structure block to the END_NODE that closes /reserved-memory.
        let mut p = src + off_struct;
        let end = p + size_struct;
        let mut depth = 0u32;
        let mut target_depth: Option<u32> = None;
        let mut insert_at: Option<usize> = None;
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    let name = p;
                    let mut n = 0usize;
                    while rd8(p + n) != 0 {
                        n += 1;
                    }
                    p = (p + n + 1 + 3) & !3;
                    depth += 1;
                    if depth == 2 && target_depth.is_none() && name_eq(name, b"reserved-memory") {
                        target_depth = Some(depth);
                    }
                }
                END_NODE => {
                    if target_depth == Some(depth) {
                        insert_at = Some(p - 4);
                        break;
                    }
                    depth -= 1;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    p = (p + 8 + len + 3) & !3;
                }
                NOP => {}
                END => break,
                _ => return None,
            }
        }
        let insert_at = insert_at?;
        // One node: BEGIN_NODE + 16-byte name, PROP reg (len 12: 2 address cells + 1 size cell), PROP no-map (len 0), END_NODE = 60 bytes.
        // The size is ONE cell because husky's /reserved-memory carries #address-cells = 2 and #size-cells = 1 (every sibling node's reg is 12 bytes).
        // Until 2026-10-19 this wrote four cells: Linux read the first size cell — 0 — and reserved nothing, so the hv's 64 MiB sat in the page allocator; Mahere's buffers and kernel structures landed in the hv's statics and stacks, and the hv's writes landed in theirs (HV.md, "the reservation that never was").
        let node_len = 4 + 16 + (12 + 12) + 12 + 4;
        let new_total = total + node_len;
        if new_total > dst_max {
            return None;
        }
        // Everything up to the insertion point, byte for byte (header fixed up after).
        let head = insert_at - src;
        copy(dst, src, head);
        let mut q = dst + head;
        for (name, base, size) in [(if cfg!(hv_akita) { b"hv@900000000\0\0\0\0" } else if cfg!(hv_komodo) { b"hv@bfc000000\0\0\0\0" } else { b"hv@afc000000\0\0\0\0" }, super::HV_BASE, super::HV_SIZE)] {
            wr32(q, BEGIN_NODE);
            q += 4;
            for (k, &c) in name.iter().enumerate() {
                wr8(q + k, c);
            }
            q += 16;
            wr32(q, PROP);
            wr32(q + 4, 12);
            wr32(q + 8, reg_off);
            wr32(q + 12, (base >> 32) as u32);
            wr32(q + 16, base as u32);
            wr32(q + 20, size as u32);
            q += 24;
            wr32(q, PROP);
            wr32(q + 4, 0);
            wr32(q + 8, nomap_off);
            q += 12;
            wr32(q, END_NODE);
            q += 4;
        }
        // The rest of the structure block and the strings block that follows it.
        copy(q, insert_at, total - head);
        wr32(dst + 4, new_total as u32);
        wr32(dst + 12, (off_strings + node_len) as u32);
        wr32(dst + 36, (size_struct + node_len) as u32);
        Some(new_total)
    }

    /// The value of `/chosen/<name>`: (its address, its length).
    pub fn chosen_prop(dtb: usize, want: &[u8]) -> Option<(usize, usize)> {
        if rd32(dtb) != MAGIC {
            return None;
        }
        let strings = dtb + rd32(dtb + 12) as usize;
        let mut p = dtb + rd32(dtb + 8) as usize;
        let end = p + rd32(dtb + 36) as usize;
        let (mut depth, mut chosen) = (0u32, false);
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    let name = p;
                    let mut n = 0usize;
                    while rd8(p + n) != 0 {
                        n += 1;
                    }
                    p = (p + n + 1 + 3) & !3;
                    depth += 1;
                    chosen = depth == 2 && name_eq(name, b"chosen");
                }
                END_NODE => {
                    if chosen && depth == 2 {
                        return None;
                    }
                    depth -= 1;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    if chosen && name_eq(strings + rd32(p + 4) as usize, want) {
                        return Some((p + 8, len));
                    }
                    p = (p + 8 + len + 3) & !3;
                }
                NOP => {}
                _ => return None,
            }
        }
        None
    }

    /// A one- or two-cell big-endian value.
    pub fn cells(at: usize, len: usize) -> u64 {
        if len == 8 { (rd32(at) as u64) << 32 | rd32(at + 4) as u64 } else { rd32(at) as u64 }
    }
    pub fn set_cells(at: usize, len: usize, v: u64) {
        if len == 8 {
            wr32(at, (v >> 32) as u32);
            wr32(at + 4, v as u32);
        } else {
            wr32(at, v as u32);
        }
    }

    /// Every `compatible` property entry exactly `from` becomes `to`, in place (same length, so nothing moves); a driver matching `from` then never probes. Returns the entries rewritten.
    pub fn rename_compatible(dtb: usize, from: &[u8], to: &[u8]) -> u32 {
        if rd32(dtb) != MAGIC || from.len() != to.len() {
            return 0;
        }
        let strings = dtb + rd32(dtb + 12) as usize;
        let mut p = dtb + rd32(dtb + 8) as usize;
        let end = p + rd32(dtb + 36) as usize;
        let mut done = 0u32;
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    while rd8(p) != 0 {
                        p += 1;
                    }
                    p = (p + 1 + 3) & !3;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    let name = strings + rd32(p + 4) as usize;
                    let val = p + 8;
                    if name_eq(name, b"compatible") {
                        // The value is NUL-separated strings; each entry starts at 0 or just past a NUL.
                        let mut s = 0usize;
                        while s < len {
                            // External input (ABL's tree): the entry and its NUL must lie inside this property, or the match would read into the next token.
                            if s + from.len() < len && name_eq(val + s, from) {
                                for (k, &c) in to.iter().enumerate() {
                                    wr8(val + s + k, c);
                                }
                                done += 1;
                            }
                            while s < len && rd8(val + s) != 0 {
                                s += 1;
                            }
                            s += 1;
                        }
                    }
                    p = (val + len + 3) & !3;
                }
                END => break,
                _ => {}
            }
        }
        done
    }

    /// In every node named exactly `node`, the property named `from` is given the name `to` (a name the tree already holds), in place: its name offset alone changes, so nothing moves and no other node's property of that name is touched. Returns the properties renamed.
    pub fn retarget_prop(dtb: usize, node: &[u8], from: &[u8], to: &[u8]) -> u32 {
        if rd32(dtb) != MAGIC {
            return 0;
        }
        let (strings, size) = (dtb + rd32(dtb + 12) as usize, rd32(dtb + 32) as usize);
        let (Some(from_off), Some(to_off)) = (find_string(strings, size, from), find_string(strings, size, to)) else {
            return 0;
        };
        let mut p = dtb + rd32(dtb + 8) as usize;
        let end = p + rd32(dtb + 36) as usize;
        // Depth of the walk, and the depth of the node being patched while inside one (0: outside).
        let (mut depth, mut inside, mut done) = (0u32, 0u32, 0u32);
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    depth += 1;
                    if inside == 0 && name_eq(p, node) {
                        inside = depth;
                    }
                    while rd8(p) != 0 {
                        p += 1;
                    }
                    p = (p + 1 + 3) & !3;
                }
                END_NODE => {
                    if inside == depth {
                        inside = 0;
                    }
                    depth -= 1;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    if inside == depth && rd32(p + 4) == from_off {
                        wr32(p + 4, to_off);
                        done += 1;
                    }
                    p = (p + 8 + len + 3) & !3;
                }
                END => break,
                _ => {}
            }
        }
        done
    }

    /// Every node named exactly `from` (no unit address) is renamed `to`, in place (same length, so nothing moves). Returns the nodes renamed.
    pub fn rename_node(dtb: usize, from: &[u8], to: &[u8]) -> u32 {
        if rd32(dtb) != MAGIC || from.len() != to.len() {
            return 0;
        }
        let mut p = dtb + rd32(dtb + 8) as usize;
        let end = p + rd32(dtb + 36) as usize;
        let mut done = 0u32;
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    if name_eq(p, from) {
                        for (k, &c) in to.iter().enumerate() {
                            wr8(p + k, c);
                        }
                        done += 1;
                    }
                    while rd8(p) != 0 {
                        p += 1;
                    }
                    p = (p + 1 + 3) & !3;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    p = (p + 8 + len + 3) & !3;
                }
                END => break,
                _ => {}
            }
        }
        done
    }

    /// FERROS_HV_CORE: in the pin banks `gpa4` and `gpa6`, each `interrupts` entry `<GIC_SPI from type 0>` whose `from` is in `map` becomes `<GIC_SPI to IRQ_TYPE_EDGE_RISING 0>`, in place (same length). The banks' per-pin wakeup interrupts are what the pin controller chains each EINT from, so Linux then takes the keys from the proxies the hv core raises and never touches the real lines. Returns the entries rewritten.
    pub fn retarget_keys(dtb: usize, map: &[(u32, u32)]) -> u32 {
        if rd32(dtb) != MAGIC {
            return 0;
        }
        let strings = dtb + rd32(dtb + 12) as usize;
        let mut p = dtb + rd32(dtb + 8) as usize;
        let end = p + rd32(dtb + 36) as usize;
        let (mut depth, mut bank, mut done) = (0u32, None::<u32>, 0u32);
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    let name = p;
                    let mut n = 0usize;
                    while rd8(p + n) != 0 {
                        n += 1;
                    }
                    p = (p + n + 1 + 3) & !3;
                    depth += 1;
                    if name_eq(name, b"gpa4") || name_eq(name, b"gpa6") {
                        bank = Some(depth);
                    }
                }
                END_NODE => {
                    if bank == Some(depth) {
                        bank = None;
                    }
                    depth -= 1;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    let name = strings + rd32(p + 4) as usize;
                    let val = p + 8;
                    if bank == Some(depth) && len % 16 == 0 && name_eq(name, b"interrupts") {
                        for e in 0..len / 16 {
                            let cell = val + e * 16;
                            if rd32(cell) != 0 {
                                continue;
                            }
                            if let Some(&(_, to)) = map.iter().find(|m| m.0 == rd32(cell + 4)) {
                                wr32(cell + 4, to);
                                wr32(cell + 8, 1);
                                done += 1;
                            }
                        }
                    }
                    p = (val + len + 3) & !3;
                }
                NOP => {}
                _ => break,
            }
        }
        done
    }

    /// The pmsg half of ramoops ends where the ONCE page starts (owner, 2026-11-21; main.rs `stage2_protect`): Linux lays its zones out from the region's base, no dmesg records (record-size 0 here: none are allocated and none take room), the console, ftrace, then pmsg, so pmsg starts at base + console-size + ftrace-size (G#FD5F_F000 on husky and akita, 2 MiB: zuma-rmem.dtsi `ramoops_mem@fd3ff000`, console-size and pmsg-size 2 MiB, no record-size). Its `pmsg-size` becomes `page - start` (4 KiB) when the page falls inside it, in place (same length), so Linux's own ring never runs into the read-only page and its user copies (pmsg is written with copy_from_user, stores in pairs with writeback, which a dropped write would leave unadvanced) never fault there. Returns the new size, or None when the node or the layout is not the one measured (the tree then left as it was; the page stays read-only either way).
    pub fn shrink_pmsg(dtb: usize, page: u64) -> Option<u64> {
        if rd32(dtb) != MAGIC {
            return None;
        }
        let strings = dtb + rd32(dtb + 12) as usize;
        let mut p = dtb + rd32(dtb + 8) as usize;
        let end = p + rd32(dtb + 36) as usize;
        let (mut depth, mut node) = (0u32, None::<u32>);
        // (address, length) of reg, record-size, console-size, ftrace-size, pmsg-size in the ramoops node.
        let mut found: [Option<(usize, usize)>; 5] = [None; 5];
        let names: [&[u8]; 5] = [b"reg", b"record-size", b"console-size", b"ftrace-size", b"pmsg-size"];
        while p < end {
            let tok = rd32(p);
            p += 4;
            match tok {
                BEGIN_NODE => {
                    let name = p;
                    let mut n = 0usize;
                    while rd8(p + n) != 0 {
                        n += 1;
                    }
                    p = (p + n + 1 + 3) & !3;
                    depth += 1;
                    if node.is_none() && n >= 7 && (0..7).all(|k| rd8(name + k) == b"ramoops"[k]) {
                        node = Some(depth);
                    }
                }
                END_NODE => {
                    if node == Some(depth) {
                        break;
                    }
                    depth -= 1;
                }
                PROP => {
                    let len = rd32(p) as usize;
                    let name = strings + rd32(p + 4) as usize;
                    if node == Some(depth) {
                        for (k, want) in names.iter().enumerate() {
                            if name_eq(name, want) {
                                found[k] = Some((p + 8, len));
                            }
                        }
                    }
                    p = (p + 8 + len + 3) & !3;
                }
                NOP => {}
                _ => return None,
            }
        }
        let value = |k: usize| found[k].filter(|&(_, len)| len == 4 || len == 8).map(|(at, len)| cells(at, len));
        let (reg, reg_len) = found[0]?;
        // reg with two address cells and one or two size cells (zuma-rmem.dtsi: `<0 0xfd3ff000 0x400000>`, reserved-memory's #address-cells 2, #size-cells 1); anything else is not the layout measured.
        if !(reg_len == 12 || reg_len == 16) || value(1).unwrap_or(0) != 0 {
            return None;
        }
        let base = cells(reg, 8);
        let start = base + value(2).unwrap_or(0) + value(3).unwrap_or(0);
        let (at, len) = found[4]?;
        let size = cells(at, len);
        if !(start < page && page < start + size) {
            return None;
        }
        set_cells(at, len, page - start);
        Some(page - start)
    }
}

// ---------------------------------------------------------------- the hv's own core (FERROS_HV_CORE, HV.md "The chords under Android")
//
// The chords under Android, taken by interrupt rather than by polling on traps (owner, 2026-11-01). The group-0 route is closed (IGROUPR is RAZ/WI from the non-secure side), so the hv owns a core instead: A510 core 3, started by the hv with PSCI CPU_ON at Linux's first CPU_ON (its distributor is set up by then) and refused to Linux. It sleeps in WFI at EL2 with the three keys' SPIs routed to it (GICD_IROUTER is non-secure-writable). On each key edge it reads all three keys: volume up + volume down = SYSTEM_OFF, power + volume up = reset to ferros (the gate's FERROS_ONCE); anything else clears the pin's EINT pend bit and raises the key's proxy SPI, which the DTB patch made Linux's parent for that pin, so Android sees every key as before.
// Counters (u64 words from G#FD60_0D00, ramoops page, kept through a warm reset): 0 magic, 1 CPU_ONs the hv issued for its core, 2 the last result, 3 times the core entered, 4 interrupts taken, 5 forwarded to Linux, 6 empty wakes, 7 Linux CPU_ONs refused, 8 stops for system suspend, 9 the last AFFINITY_INFO at stop (1 = off), 10 power + volume up, 11 volume up + volume down, 12 the last INTID, 13 the redistributor frame (G#FF none), 14 unknown INTIDs, 15 DTB cells retargeted, 16-22 and 23-31 the jump (`jump`).
// The jump's own words (seven u64 from G#FD60_0CC8, the same page; `JUMP_WORDS`): the counter at the chord and at each step, and what the hv core and the watchdogs held.
mod hvcore {
    use core::arch::asm;
    use core::ptr::{read_volatile, write_volatile};

    pub const MPIDR: u64 = 0x300;
    const GICD: usize = 0x1040_0000;
    const GICR: usize = 0x1044_0000;
    const GICR_STRIDE: usize = 0x2_0000;
    const ALIVE: usize = 0x154D_0000;
    const GPA4_DAT: usize = ALIVE + 0x84;
    const GPA6_DAT: usize = ALIVE + 0xA4;
    const EINT_PEND: usize = ALIVE + 0xA00;
    const GPA4_EINT: usize = 0x10;
    const GPA6_EINT: usize = 0x14;
    /// The DTB's SPI numbers: the key's real line → its proxy. zuma assigns SPIs up to 839 and zuma-hybrid takes 900 and 901; the GIC implements lines to 959.
    pub const DT_SPIS: [(u32, u32); 3] = [(28, 950), (29, 951), (32, 952)];
    /// (INTID, its bank's EINT offset, pin, the proxy's INTID), in DT_SPIS order.
    const KEYS: [(u32, usize, u32, u32); 3] = [(32 + 28, GPA4_EINT, 0, 32 + 950), (32 + 29, GPA4_EINT, 1, 32 + 951), (32 + 32, GPA6_EINT, 2, 32 + 952)];
    /// Raised by a core in the hv that wants the hv core off (system suspend).
    const STOP_INTID: u32 = 32 + 953;
    const STATS: usize = 0xFD60_0D00;
    const MAGIC: u64 = 0x4856_434F_5245_3031; // "HVCORE01"

    static mut ENABLED: bool = false;
    static mut RUNNING: bool = false;
    static mut STOP: bool = false;

    fn rd(a: usize) -> u32 {
        unsafe { read_volatile(a as *const u32) }
    }
    fn wr(a: usize, v: u32) {
        unsafe { write_volatile(a as *mut u32, v) }
    }
    fn stat(i: usize, add: u64) {
        unsafe {
            let p = (STATS + i * 8) as *mut u64;
            write_volatile(p, read_volatile(p) + add);
        }
    }
    fn set(i: usize, v: u64) {
        unsafe { write_volatile((STATS + i * 8) as *mut u64, v) };
    }

    /// After the DTB patch: how many key cells now point at the proxies; the hv core runs only when all three do. (The counters were cleared by `save_for_jump`, on the Android path only: the ferros path leaves the last session's counters for ferros to read.)
    pub fn retargeted(retargeted: u32) {
        set(15, retargeted as u64);
        unsafe { write_volatile(&raw mut ENABLED, retargeted == DT_SPIS.len() as u32) };
    }

    pub fn enabled() -> bool {
        unsafe { read_volatile(&raw const ENABLED) }
    }

    pub fn refused() {
        stat(7, 1);
    }

    fn smc(fid: u64, a: u64, b: u64, c: u64) -> u64 {
        let r: u64;
        unsafe {
            asm!("smc #0", inout("x0") fid => r, inout("x1") a => _, inout("x2") b => _, inout("x3") c => _,
                out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _, out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
        }
        r
    }

    /// Start the hv core if it is not running. Called from Linux's CPU_ON traps, which Linux issues one at a time.
    pub fn ensure_running() {
        unsafe {
            if read_volatile(&raw const RUNNING) {
                return;
            }
            write_volatile(&raw mut STOP, false);
            let r = smc(0xC400_0003, MPIDR, super::_hvcore as *const () as u64, 0);
            stat(1, 1);
            set(2, r);
            // 0 started; -4 ALREADY_ON (on from a start this record lost).
            write_volatile(&raw mut RUNNING, r == 0 || r == -4i64 as u64);
        }
    }

    /// Switch the hv core off and wait (up to 64 ms) until PSCI reports it off.
    pub fn stop() {
        unsafe {
            if !read_volatile(&raw const RUNNING) {
                return;
            }
            write_volatile(&raw mut STOP, true);
            asm!("dsb sy");
            wr(GICD + 0x200 + (STOP_INTID as usize / 32) * 4, 1 << (STOP_INTID % 32));
            let (f, t0): (u64, u64);
            asm!("mrs {f}, cntfrq_el0", "mrs {t}, cntpct_el0", f = out(reg) f, t = out(reg) t0);
            let mut r;
            loop {
                r = smc(0xC400_0004, MPIDR, 0, 0);
                let t: u64;
                asm!("mrs {t}, cntpct_el0", t = out(reg) t);
                if r == 1 || t.wrapping_sub(t0) > f >> 4 {
                    break;
                }
            }
            stat(8, 1);
            set(9, r);
            write_volatile(&raw mut RUNNING, false);
        }
    }

    /// This core's redistributor frame (GICR_TYPER[63:32] = its affinity).
    fn my_gicr() -> Option<usize> {
        for i in 0..16usize {
            let base = GICR + i * GICR_STRIDE;
            if rd(base + 0x0C) == MPIDR as u32 {
                return Some(base);
            }
            if rd(base + 0x08) & (1 << 4) != 0 {
                break;
            }
        }
        None
    }

    fn pressed(dat: usize, pin: u32) -> bool {
        rd(dat) & (1 << pin) == 0
    }

    /// Reset into the gate with FERROS_ONCE left for it: ferros, no question. The reset is marked clean in the DSS header so the bootloader takes it for a reboot, not a crash.
    fn to_ferros() -> ! {
        super::pstore::log(&[b"\nferros hv: power + volume up -- to ferros\n"]);
        unsafe {
            write_volatile(super::gate::FERROS_ONCE_ADDR as *mut u64, super::gate::FERROS_ONCE);
            write_volatile((super::chord::DSS_HEADER + 0x300) as *mut u32, 0xCAFE);
            write_volatile((super::chord::DSS_HEADER + 0x100) as *mut u32, 0);
            for cpu in 0..9 {
                write_volatile((super::chord::DSS_HEADER + 0x500 + cpu * 4) as *mut u32, 0);
            }
            asm!("dsb sy");
            asm!("smc #0", in("x0") 0x8400_0009u64);
        }
        loop {
            unsafe { asm!("wfe") };
        }
    }

    // ---- the jump to ferros (power + volume up): no reset, no bootloader ----
    // At boot, before Linux runs, the hv keeps what ferros reads at entry and Linux will reuse: the packed image, ABL's device tree, and the bootconfig at the end of the initrd (the copy's /chosen initrd range pointed at the kept tail). In the hv's reservation, above the gate's splash save (G#A_FD00_0000, 32 MiB) and below the report page.
    const JUMP_IMAGE: usize = crate::HV_BASE as usize + 0x300_0000;
    const JUMP_IMAGE_MAX: usize = 0xC0_0000;
    const JUMP_DTB: usize = crate::HV_BASE as usize + 0x3C0_0000;
    const JUMP_DTB_MAX: usize = 0x10_0000;
    const JUMP_BOOTCONFIG: usize = crate::HV_BASE as usize + 0x3D0_0000;
    /// The bootconfig text and its 12-byte trailer sit at the initrd's end and run to a few KiB; the last 64 KiB are kept (all of it when the initrd is shorter).
    const JUMP_BOOTCONFIG_MAX: u64 = 0x1_0000;
    const FERROS_LINK: usize = 0x8008_0000;
    /// Where the jump puts the kept bootconfig for ferros: below its link base, in DRAM nothing touches before ferros reads it, and under 4 GiB because `/chosen` carries the initrd range in one-cell values (the first jump read none, SLOT_MARK G#11, with the copy at G#A_FFD0_0000).
    const LOW_BOOTCONFIG: usize = 0x8004_0000;
    /// The display engines' IOMMUs (zuma-sysmmu.dtsi sysmmu_dpuf0/1): Android leaves translation on with its own tables; ferros gives the DPU physical addresses, as after the bootloader. Measured on the first jump: VM0 control G#25, the panel showed static and then black.
    const DPU_SYSMMUS: [usize; 2] = [0x1984_0000, 0x19C4_0000];
    /// DECON0's trigger control (gate.rs): the hardware trigger enable (bit 0) and its mask (bit 4). The panel is in command mode, so the engine fetches a frame only when the trigger fires.
    const DECON0_TRIG_CON: usize = 0x1947_0030;
    /// The always-on S2MPUs set to deny-all at the jump (zuma-s2mpu.dtsi): hsi1, hsi2, misc, and cpucl0 (the CoreSight system's bus master: the debug port's memory access, STM and the trace sinks; not the cores — deny-all on it with ferros running, 2026-11-04, left every core, the display and USB running).
    // cpucl0 is not here: closed at a jump (2026-11-04) the jumped ferros froze right after opening its vault, every core silent, the killswitch with them — most likely Android's trace still running on the cores ferros takes over, its sink cut off from memory, the trace backing up into the cores. It needs tracing switched off on every core first (TRFCR); until then ferros closes it on cold boots only.
    const DENY_AT_JUMP: [usize; 3] = [0x1209_0000, 0x131F_0000, 0x101F_0000];

    /// One S2MPU (v9, its non-secure registers; ferros_kernel s2mpu.rs has the same map) set to let no VID reach any memory: every context valid, every L1 entry no-access (GiB 4-33 are no-access in hardware), the caches invalidated and synced, then protection on with error responses. False when it is not a v9 or the sync never completed.
    fn s2mpu_deny_all(s: usize) -> bool {
        if rd(s + 0x060) & 0xFFFF_0000 != 0x9000_0000 {
            return false;
        }
        let n = (rd(s + 0x100) & 0xF) as u32;
        let mut ctx = 0u32;
        for i in 0..n.min(8) {
            ctx |= (i | 8) << (4 * i);
        }
        wr(s + 0x104, ctx);
        for vid in 0..8usize {
            for g in (0..4usize).chain(34..64) {
                wr(s + 0x4004 + vid * 0x200 + g * 8, 0);
            }
        }
        unsafe { asm!("dsb sy") };
        wr(s + 0x1000, 1);
        wr(s + 0x102C, 1);
        let (t0, f) = now();
        while rd(s + 0x1030) & 1 == 0 || rd(s + 0x068) & 3 == 3 {
            if now().0.wrapping_sub(t0) > f / 100 {
                return false;
            }
        }
        wr(s + 0x070, 0xFF);
        wr(s + 0x000, 0);
        wr(s + 0x050, 0xFF);
        wr(s + 0x010, 0);
        unsafe { asm!("dsb sy") };
        true
    }
    const WATCHDOGS: [usize; 2] = [0x1006_0000, 0x1007_0000];
    /// The count the jump arms the cluster watchdogs with, twice (`arm_watchdogs`): ticks of 1.333 ms (prescaler G#FF, divider 128).
    /// The re-arm's count (owner, 2026-11-05: measure the jump, then lower it) was 750, the kernel's own 1 s window (platform.rs WDT_COUNT), while the kept image was a kernel: the jump's stretch from the re-arm to ferros's arm_safety measured 323 ms on the first chord after the stamp went in (DIAG WDT_HANDOVER_US); until then the re-arm was G#FFFF, ~87 s.
    /// Since 2026-12-11 the kept image is the seed, which runs about 0.9 s before the kernel it starts has run an instruction and feeds nothing, so 1 s would end every jump inside the seed. 2^12 ticks, 5.46 s, is the kernel's own count for its restart thru the seed, with the arithmetic there (ferros_kernel platform.rs SEED_WDT_COUNT).
    /// The first arm (2026-12-12) covers the freeze, at most 1 s by its own deadline, and the TRNG calls, about 0.4 s for the pool: under 1.5 s of the 5.46.
    const JUMP_WDT_COUNT: u32 = 1 << 12;
    /// The jump's own words in the ramoops page, after the hand-off trace's last core word (`TRACE` + G#80 + 9 words): seven u64 from G#FD60_0CC8, written by `jump` alone and kept thru a warm reset.
    /// 0 the counter (CNTPCT) when the jump began; 1 the counter at the last step written to counter 19; 2 the hv core's SCTLR_EL2 at the chord; 3 its CPTR_EL2 as EL3 left it, before the jump set it; 4 cluster 0's watchdog as Android ran it, read after the freeze (WTCON low, WTCNT high); 5 the same read back right before the branch into the seed (WTCON G#FF39 and a count below G#1000 say the arm took and runs); 6 the kill chord's pins at the branch (gpa4 DAT low, gpa6 DAT high).
    const JUMP_WORDS: usize = TRACE + 0xC8;
    /// Every core but this one (MPIDR Aff1 0-8 without 3).
    const OTHERS: u32 = 0x1F7;
    static mut IMAGE_LEN: usize = 0;
    static mut FREEZE: bool = false;

    fn copy64(src: usize, dst: usize, len: usize) {
        for k in 0..len.div_ceil(8) {
            unsafe { write_volatile((dst + k * 8) as *mut u64, read_volatile((src + k * 8) as *const u64)) };
        }
    }

    fn jump_word(i: usize, v: u64) {
        unsafe { write_volatile((JUMP_WORDS + i * 8) as *mut u64, v) };
    }

    /// One step of the jump done: its number in counter 19 and the counter beside it (`JUMP_WORDS` word 1), so a jump that stops says where and when.
    fn step(n: u64) {
        set(19, n);
        jump_word(1, now().0);
    }

    /// The cluster watchdogs armed with the jump's count (ferros's own arm_safety setting: prescaler G#FF, divider 128, reset on expiry).
    fn arm_watchdogs() {
        for &w in &WATCHDOGS {
            wr(w, 0);
            wr(w + 0x04, JUMP_WDT_COUNT);
            wr(w + 0x08, JUMP_WDT_COUNT);
            wr(w, 0xFF00 | (3 << 3) | (1 << 5) | 1);
        }
    }

    /// Cluster 0's watchdog as it stands: WTCON in the low half, WTCNT in the high.
    fn watchdog_word() -> u64 {
        rd(WATCHDOGS[0]) as u64 | (rd(WATCHDOGS[0] + 0x08) as u64) << 32
    }

    /// The kill chord inside the jump (owner: the killswitch works everywhere; "the jump is a killswitch").
    /// Once the hv core is in `jump` it takes no interrupt again, so nothing read the keys from the chord until ferros armed its own killswitch: volume up + volume down did nothing while a jump hung (the owner, 2026-12-12).
    /// Read here in every loop the jump waits in, and between its firmware calls; a call that never returns is past this and is the watchdog's.
    fn kill_check() {
        if pressed(GPA4_DAT, 1) && pressed(GPA6_DAT, 2) {
            stat(11, 1);
            super::chord::power_off();
        }
    }

    /// On the Android path, before Linux: the counters cleared, then the image, the device tree and the bootconfig kept.
    pub fn save_for_jump(dtb: usize) {
        for i in 0..32 {
            set(i, 0);
        }
        set(0, MAGIC);
        // The suspend trail starts fresh with each Android boot.
        for i in 0..16 {
            super::susp(i, 0, false);
        }
        super::susp(0, super::SUSP_MAGIC, false);
        keep(dtb);
    }

    /// The ferros restart's record (ferros_kernel restart.rs, owner 2026-11-10: power + volume up inside ferros restarts it "jump style", no bootloader): in the bootconfig's MiB past the 64 KiB it uses, [magic "FERROSK1", the image's length, the bootconfig's length], written last, once all three are in place.
    /// The magic was "FERROSKP" while only FERROS_HV_CORE builds wrote the record. An hv that writes "FERROSK1" writes it, or zeroes it, at every boot that goes to ferros, so a kernel that finds it under this boot's gate mark has this boot's image; a record an older hv left in DRAM before a warm reset is no longer taken.
    const KEPT: usize = JUMP_BOOTCONFIG + 0x8_0000;
    const KEPT_MAGIC: u64 = 0x314B_534F_5252_4546;

    /// On ferros's own path, before the gate starts it: the same three kept as for the jump, so a restart from ferros finds them, the counters left for ferros to read as before.
    pub fn keep_for_restart(dtb: usize) {
        keep(dtb);
    }

    /// The packed image, ABL's device tree (its initrd range pointed at the low bootconfig copy) and the bootconfig kept in the hv's reservation, then the record.
    fn keep(dtb: usize) {
        unsafe { write_volatile(KEPT as *mut u64, 0) };
        let Some((src, len)) = super::gate::ferros_image() else { return };
        let be = |a: usize| u32::from_be(unsafe { read_volatile(a as *const u32) }) as usize;
        let size = be(dtb + 4);
        if len > JUMP_IMAGE_MAX || be(dtb) != 0xD00D_FEED || size > JUMP_DTB_MAX {
            return;
        }
        copy64(src, JUMP_IMAGE, len);
        copy64(dtb, JUMP_DTB, size);
        let mut kept_bc = 0u64;
        if let (Some((s_at, s_len)), Some((e_at, e_len))) = (super::fdt::chosen_prop(JUMP_DTB, b"linux,initrd-start"), super::fdt::chosen_prop(JUMP_DTB, b"linux,initrd-end")) {
            let (s, e) = (super::fdt::cells(s_at, s_len), super::fdt::cells(e_at, e_len));
            if e > s {
                let n = if e - s < JUMP_BOOTCONFIG_MAX { e - s } else { JUMP_BOOTCONFIG_MAX };
                for k in 0..n as usize {
                    unsafe { write_volatile((JUMP_BOOTCONFIG + k) as *mut u8, read_volatile((e as usize - n as usize + k) as *const u8)) };
                }
                super::fdt::set_cells(s_at, s_len, LOW_BOOTCONFIG as u64);
                super::fdt::set_cells(e_at, e_len, LOW_BOOTCONFIG as u64 + n);
                set(22, n);
                kept_bc = n;
            }
        }
        unsafe { write_volatile(&raw mut IMAGE_LEN, len) };
        set(21, len as u64);
        unsafe {
            write_volatile((KEPT + 8) as *mut u64, len as u64);
            write_volatile((KEPT + 16) as *mut u64, kept_bc);
            asm!("dsb sy");
            write_volatile(KEPT as *mut u64, KEPT_MAGIC);
            asm!("dsb sy");
        }
    }

    pub fn freezing() -> bool {
        unsafe { read_volatile(&raw const FREEZE) }
    }

    /// The jump's mailbox (2026-11-02), in the hv's reservation below the report page: one 32-byte slot per core, [entry, context, state]. A parked core sets state 1 and waits; ferros, started by the jump, starts a core by writing its context and then its entry (ferros_kernel platform::start_core) instead of calling PSCI CPU_ON.
    /// The jump's TRNG pool for ferros (see `jump`): G#A_FFE0_0000, between the jump's bootconfig and the mailbox. [magic "TRNGPOOL", words drawn, words].
    pub const TRNG_POOL: usize = crate::HV_BASE as usize + 0x3E0_0000;
    pub const TRNG_POOL_MAGIC: u64 = 0x4C4F_4F50_474E_5254;
    const TRNG_POOL_WORDS: usize = 1278;
    pub const MAILBOX: usize = crate::HV_BASE as usize + 0x3FE_0000;
    /// The hand-off's trace in the ramoops page (survives the warm reset a failed jump ends in; the mailbox does not): per core, when ferros asked (+G#80), when the parked core took its entry (+G#0), when it reached ferros's Rust (-G#80, written by ferros). Cleared at each jump.
    pub const TRACE: usize = 0xFD60_0C00;

    /// A Linux core caught by the freeze: counted in its own word (23 + core), then parked at EL2 on the mailbox, powered. Not PSCI CPU_OFF: every way back from an Android core's power-down went through the secure firmware and the power-management core, and that round trip hung on one jump in two (core 0's CPU_ON, then the KOHI worker's, even with the power-mode hint set as Linux sets it: the seventeenth to twentieth jumps). The core leaves its interrupt group off, cleans its own caches (its L1 and L2 may hold Linux's dirty lines), and waits; when an entry appears it drops its stale instructions and branches there at EL2 with the MMU off, as a core fresh from CPU_ON would start, x0 = the context.
    pub fn park() -> ! {
        let m: u64;
        unsafe { asm!("mrs {v}, mpidr_el1", v = out(reg) m) };
        let core = ((m >> 8) & 0xF) as usize;
        stat(23 + core, 1);
        unsafe { asm!("msr s3_0_c12_c12_7, xzr", "isb") }; // ICC_IGRPEN1_EL1
        flush_levels(2);
        let slot = MAILBOX + core * 32;
        unsafe {
            write_volatile(slot as *mut u64, 0);
            write_volatile((slot + 8) as *mut u64, 0);
            write_volatile((slot + 16) as *mut u64, 1);
            asm!("dsb sy");
            loop {
                asm!("wfe");
                let entry = read_volatile(slot as *const u64);
                if entry != 0 {
                    let ctx = read_volatile((slot + 8) as *const u64);
                    let t: u64;
                    asm!("mrs {t}, cntpct_el0", t = out(reg) t);
                    write_volatile((TRACE + core * 8) as *mut u64, t | 1);
                    write_volatile((slot + 16) as *mut u64, 2);
                    asm!("dsb sy", "ic iallu", "dsb sy", "isb");
                    asm!("br {e}", e = in(reg) entry, in("x0") ctx, options(noreturn));
                }
            }
        }
    }

    /// Every layer's DMA engine (zuma-drm-dpu.dtsi): L0-L6 at G#1990_0000 + k·G#1000 on DPUF0, L7-L13 at G#19D0_0000 + k·G#1000 on DPUF1. Linux programs all fourteen from EL1, so none is a secure word.
    const LAYER_DMAS: [usize; 2] = [0x1990_0000, 0x19D0_0000];
    /// DECON0's window control words (WINCON), window w at + w·G#1000, eight windows; bit 0 enables the window.
    const DECON0_WINCON: usize = 0x194A_0000;
    /// RDMA_ENABLE's bits (cal_9865 regs-dpp.h): the engine busy, and the force that copies every SFR into its shadow (the active copy, + G#400) at once.
    const IDMA_OP_STATUS: u32 = 1 << 2;
    const IDMA_SFR_UPDATE_FORCE: u32 = 1 << 4;
    /// RDMA_IRQ as it reads out of reset (every source masked, the line off), with every pending source cleared in the same write (IDMA_ALL_IRQ_CLEAR, IDMA_ALL_IRQ_MASK).
    const IDMA_IRQ_RESET: u32 = 0xDFB << 16 | 0xDFB << 1;
    /// RDMA_IN_CTRL_0 as it reads out of reset (an unused layer on the jumped Pro, 2026-11-20): IC_MAX G#40, no compression, no rotation, format 0, alpha 0.
    const IDMA_IN_CTRL_RESET: u32 = 0x0040_0000;
    /// The DMA words that say what the engine fetches and from where (regs-dpp.h): the source size, offset and image size, the block, the four plane addresses and strides, SBWC's and AFBC's parameters, AFBC recovery. Each reads 0 out of reset.
    const IDMA_FETCH_WORDS: [usize; 17] = [0x10, 0x14, 0x18, 0x1C, 0x20, 0x24, 0x40, 0x44, 0x48, 0x4C, 0x50, 0x54, 0x58, 0x5C, 0x64, 0x70, 0x80];

    /// Android's layers taken out of every DMA engine before translation goes off: the jump is a killswitch, and nothing Android set up is adopted (owner, 2026-11-04).
    /// The jump of 2026-11-20 (the Pro, b1053) left four layers loaded with Android's AFBC buffers at its IOVAs (L0 and L7 at G#F900_0000 and G#E900_0000, L2, L9), their shadows included. ferros's first frame latched L0's as Android left it, read G#F900_1F80 as a physical address, the DPU's S2MPU denied it, and DMA0 stayed busy for good: one frame start, then a black screen.
    /// Each engine: idle waited for (a frame ends within 1/64 s), its interrupts masked and cleared, every fetch word to its reset value, then the update forced so the shadows hold the same: no layer can fetch thru an Android address again, whatever triggers it.
    /// Measured on the jumped Pro before building this: the force copies SFR to shadow at once on an idle engine and clears itself; the soft reset (IDMA_SRESET) never completed on an idle engine, so it is not used.
    /// Every window off as well (WINCON, latched at the next frame start, which only ferros triggers).
    /// An engine still busy after its wait is left as it is (forcing an update under a running fetch is not safe) and named in the line; ferros's display server owns layer 0 again before its first frame either way.
    fn crowbar_layers(f: u64) {
        let (mut busy, mut loaded, mut held) = (0u64, 0u64, 0u64);
        for (h, &half) in LAYER_DMAS.iter().enumerate() {
            for k in 0..7usize {
                let (d, bit) = (half + k * 0x1000, 1u64 << (h * 7 + k));
                // WHY bounded: a DMA engine that never goes idle (a fetch the interconnect never answers) must not hang the jump, which would end in the APM watchdog with Android already stopped; 1/64 s is two frames at 120 Hz.
                let t0 = now().0;
                while rd(d) & IDMA_OP_STATUS != 0 && now().0.wrapping_sub(t0) < f >> 6 {
                    kill_check();
                }
                if rd(d) & IDMA_OP_STATUS != 0 {
                    busy |= bit;
                    continue;
                }
                if rd(d + 0x440) != 0 || rd(d + 0x444) != 0 || rd(d + 0x40) != 0 || rd(d + 0x44) != 0 {
                    loaded |= bit;
                }
                wr(d + 0x04, IDMA_IRQ_RESET);
                wr(d + 0x08, IDMA_IN_CTRL_RESET);
                for &o in IDMA_FETCH_WORDS.iter() {
                    wr(d + o, 0);
                }
                wr(d, rd(d) | IDMA_SFR_UPDATE_FORCE);
                if rd(d + 0x408) != IDMA_IN_CTRL_RESET || rd(d + 0x440) != 0 || rd(d + 0x444) != 0 {
                    held |= bit;
                }
            }
        }
        for w in 0..8usize {
            wr(DECON0_WINCON + w * 0x1000, 0);
        }
        unsafe { asm!("dsb sy") };
        let (mut a, mut b, mut c) = ([0u8; 16], [0u8; 16], [0u8; 16]);
        super::pstore::log(&[b"ferros hv: jump -- layers (bit k = Lk): Android's loaded ", super::pstore::hex(loaded, &mut a), b", busy and left ", super::pstore::hex(busy, &mut b), b", shadow not taken ", super::pstore::hex(held, &mut c), b"; every window off\n"]);
    }

    fn now() -> (u64, u64) {
        let (t, f): (u64, u64);
        unsafe { asm!("mrs {t}, cntpct_el0", "mrs {f}, cntfrq_el0", t = out(reg) t, f = out(reg) f) };
        (t, f)
    }

    /// Clean and invalidate every data and unified cache level this core sees, by set/way (its L1 and L2, and the cluster's L3): Linux's dirty lines must not be written back later over what the jump puts in DRAM with the MMU off. The other cores' own levels were cleaned by their power-down.
    fn flush_all() {
        flush_levels(7);
    }

    /// As flush_all, the levels below `upto` only (0-based: 0 L1, 1 L2, 2 the cluster's L3). A parking core cleans its own L1 and L2: the shared L3, cleaned by eight cores at once, made the X3 miss the jump's wait (the twenty-third jump), and the hv core cleans it once before ferros runs.
    fn flush_levels(upto: u64) {
        unsafe {
            let (clidr, mmfr2): (u64, u64);
            asm!("mrs {a}, clidr_el1", "mrs {b}, id_aa64mmfr2_el1", a = out(reg) clidr, b = out(reg) mmfr2);
            let ccidx = (mmfr2 >> 20) & 0xF != 0;
            // WHY the min: it chooses how many levels this call cleans (the caller's limit, or what CLIDR reports, whichever is fewer: 7 = every level there is); no bound is being guarded.
            let loc = ((clidr >> 24) & 7).min(upto);
            for level in 0..loc {
                if (clidr >> (level * 3)) & 7 < 2 {
                    continue;
                }
                let ccsidr: u64;
                asm!("msr csselr_el1, {l}", "isb", "mrs {c}, ccsidr_el1", l = in(reg) level << 1, c = out(reg) ccsidr);
                let line = (ccsidr & 7) + 4;
                let (ways, sets) = if ccidx { (((ccsidr >> 3) & 0x1F_FFFF) + 1, ((ccsidr >> 32) & 0xFF_FFFF) + 1) } else { (((ccsidr >> 3) & 0x3FF) + 1, ((ccsidr >> 13) & 0x7FFF) + 1) };
                let way_shift = ((ways - 1) as u32).leading_zeros() as u64;
                for way in 0..ways {
                    for set in 0..sets {
                        let v = (way << way_shift) | (set << line) | (level << 1);
                        asm!("dc cisw, {v}", v = in(reg) v);
                    }
                }
            }
            asm!("dsb sy", "isb");
        }
    }

    /// Every SPI and every core's SGIs and PPIs neither active nor pending: an interrupt Linux had acknowledged when it froze would otherwise stay active for good, and ferros would never get it again (its keys, its slice timer).
    fn gic_quiet() {
        let lines = ((rd(GICD + 0x4) & 0x1F) as usize + 1) * 32;
        for r in 1..lines / 32 {
            wr(GICD + 0x380 + r * 4, 0xFFFF_FFFF);
            wr(GICD + 0x280 + r * 4, 0xFFFF_FFFF);
        }
        for i in 0..16usize {
            let base = GICR + i * GICR_STRIDE;
            wr(base + 0x1_0000 + 0x380, 0xFFFF_FFFF);
            wr(base + 0x1_0000 + 0x280, 0xFFFF_FFFF);
            if rd(base + 0x08) & (1 << 4) != 0 {
                break;
            }
        }
        unsafe { asm!("dsb sy") };
    }

    /// Power + volume up: Android stops where it is and ferros starts on this core (the hv core), as the gate would start it. Counters: 16 jumps, 17 the cores PSCI reported off (bit per core), 18 ms until then, 19 the last step done (G#A0 stage 2 frozen and the watchdogs armed, G#A1 every core parked or off, G#A2 Android's TRNG session closed, G#A3 the TRNG pool drawn, 1 the watchdogs re-armed, G#11 the S2MPUs denied, 2 trigger masked and the layers taken, 3 GIC quiet, 4 caches cleaned, 5 the kept image copied, 6 branching into it on this core; each with its time in `JUMP_WORDS`), 20 the cores found already off (not parked) at the last check core 0's CPU_ON result, 21 the kept image's length, 22 the kept bootconfig's, 23 + core each core caught by the freeze. A freeze that does not stop every core, or a CPU_ON that fails, falls back to the reset.
    fn jump() -> ! {
        stat(16, 1);
        for i in 0..7 {
            jump_word(i, 0);
        }
        jump_word(0, now().0);
        let (sctlr, cptr): (u64, u64);
        unsafe { asm!("mrs {s}, sctlr_el2", "mrs {c}, cptr_el2", s = out(reg) sctlr, c = out(reg) cptr) };
        jump_word(2, sctlr);
        jump_word(3, cptr);
        let len = unsafe { read_volatile(&raw const IMAGE_LEN) };
        if len == 0 {
            to_ferros();
        }
        super::pstore::log(&[b"\nferros hv: power + volume up -- jumping to ferros\n"]);
        for c in 0..9usize {
            for w in 0..4 {
                unsafe { write_volatile((MAILBOX + c * 32 + w * 8) as *mut u64, 0) };
            }
            for o in [TRACE - 0x100, TRACE - 0x80, TRACE, TRACE + 0x80] {
                unsafe { write_volatile((o + c * 8) as *mut u64, 0) };
            }
        }
        unsafe {
            write_volatile(&raw mut FREEZE, true);
            asm!("dsb sy");
            super::stage2_freeze();
        }
        // The watchdogs armed here, as Android stops (2026-12-12), and again once the firmware calls below are done.
        // Until now the first arm came after those calls, and up to it the watchdogs ran as Android's daemon left them, fed here with G#FFFF under Android's prescaler (HV.md "The watchdog under Android": `WTCON 11573d`, prescaler G#57 and divider 128 on the watchdog's 24.576 MHz): 30 s.
        // So a jump that stopped in the freeze or in a firmware call (each has hung on a device: the TRNG calls, HV.md) sat 30 s on Android's last frame before the reset, and the bootloader's dump after it; the 5.46 s count did not exist yet.
        // Armed after the freeze and not before, so no keepalive of Android's daemon can land on the new setting.
        jump_word(4, watchdog_word());
        arm_watchdogs();
        step(0xA0);
        let (t0, f) = now();
        let off = loop {
            // SGI 0 to every core but this one (IRM): idle cores wake, fault on their first fetch, and park.
            unsafe { asm!("msr s3_0_c12_c11_5, {v}", "isb", v = in(reg) 1u64 << 40) };
            let mut off = 0u32;
            // Each core either parked (its mailbox slot says 1) or already off: Android takes cores offline through its own hotplug (the X3, idle, on the twenty-first jump), and a powered-off core cannot wake to park. ferros starts that one with PSCI CPU_ON, Linux's own path back from its own offline (platform::start_core). Word 20: the cores found off.
            let mut was_off = 0u32;
            for c in 0..9usize {
                if OTHERS & (1 << c) == 0 {
                    continue;
                }
                if unsafe { read_volatile((MAILBOX + c * 32 + 16) as *const u64) } == 1 {
                    off |= 1 << c;
                } else if smc(0xC400_0004, (c as u64) << 8, 0, 0) == 1 {
                    off |= 1 << c;
                    was_off |= 1 << c;
                }
            }
            set(20, was_off as u64);
            // No feed here: the loop ends within a second by its own deadline, inside the count armed above.
            kill_check();
            let (t, _) = now();
            if off == OTHERS || t.wrapping_sub(t0) > f {
                break off;
            }
            while now().0.wrapping_sub(t) < f >> 10 {}
        };
        set(17, off as u64);
        set(18, now().0.wrapping_sub(t0) * 1000 / f);
        if off != OTHERS {
            super::pstore::log(&[b"\nferros hv: jump -- not every core went off, resetting instead\n"]);
            to_ferros();
        }
        step(0xA1);
        // Android's TRNG reads are a session through EL3 (exyswd-rng.c: SMC_CMD_RANDOM G#8200_1012 with HWRNG_INIT, HWRNG_GET_DATA, HWRNG_EXIT), and Android reads random numbers all the time: a freeze inside one leaves the firmware believing Linux holds the TRNG, and ferros's first TRNG call (the key registers' self-test, or KOHI) then never returned (the twenty-sixth jump, after "ira combined"; likely the earlier KOHI-worker hangs too). Closed here as the driver closes it, up to eight tries; with no session open the firmware just says no.
        let mut trng = u64::MAX;
        for _ in 0..8 {
            kill_check();
            trng = smc(0x8200_1012, 1, 0, 0);
            if trng == 0 {
                break;
            }
        }
        step(0xA2);
        let mut h = [0u8; 16];
        super::pstore::log(&[b"\nferros hv: jump -- TRNG session closed: ", super::pstore::hex(trng, &mut h), b"\n"]);
        // Measurement for the post-jump TRNG hang (2026-11-03: two jumps in a row froze at ferros's first TRNG_RND64, with or without a suspend before, and the close above answered all ones): each Android core's last trapped SMC, a session opened and closed again here (what the firmware answers to INIT and EXIT), then the hv's own TRNG_RND64 with a line before and after, so a hang here says the firmware is wedged before ferros starts and a return says the hang is ferros's.
        for c in 0..9usize {
            let fid = unsafe { read_volatile(&raw const super::LAST_FID[c]) };
            let [a1, a2] = unsafe { read_volatile(&raw const super::LAST_ARGS[c]) };
            let (mut hf, mut h1, mut h2) = ([0u8; 16], [0u8; 16], [0u8; 16]);
            super::pstore::log(&[b"ferros hv: jump -- core ", &[b'0' + c as u8], b" last SMC ", &super::pstore::hex(fid, &mut hf)[8..16], b" x1 ", super::pstore::hex(a1, &mut h1), b" x2 ", super::pstore::hex(a2, &mut h2), b"\n"]);
        }
        let init = smc(0x8200_1012, 0, 0, 0);
        let exit = smc(0x8200_1012, 1, 0, 0);
        let (mut hi, mut he) = ([0u8; 16], [0u8; 16]);
        super::pstore::log(&[b"ferros hv: jump -- TRNG INIT ", super::pstore::hex(init, &mut hi), b" EXIT ", super::pstore::hex(exit, &mut he), b"\nferros hv: jump -- TRNG_RND64 probe\n"]);
        // The firmware TRNG's words for ferros, drawn here (HV.md, the jump): ferros's own TRNG_RND64 after a jump hung inside the firmware on about one jump in five (2026-11-03: four of some eighteen, the call never returning, the boot core lost), while the hv's calls on this same core just before ferros never did (hundreds, none hung). So ferros takes none after a jump: these words are its TRNG source until its own boot is done (kohi::trng_words takes them, wiping each word as it goes; the rest is wiped when KOHI's gather is done). A pool: magic, words drawn, then the words in the order ferros's own call returns them (x3, x2, x1). 1278 words: KOHI's 1024 and the key self-test's hundred, with room.
        let mut drawn = 0usize;
        let mut status = 0u64;
        while drawn + 3 <= TRNG_POOL_WORDS {
            kill_check();
            let (st, x1, x2, x3): (u64, u64, u64, u64);
            unsafe {
                asm!("smc #0", inout("x0") 0xC400_0053u64 => st, inout("x1") 192u64 => x1, inout("x2") 0u64 => x2, inout("x3") 0u64 => x3,
                    out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _, out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
            }
            if st != 0 {
                status = st;
                break;
            }
            for (k, w) in [x3, x2, x1].iter().enumerate() {
                unsafe { write_volatile((TRNG_POOL + 16 + (drawn + k) * 8) as *mut u64, *w) };
            }
            drawn += 3;
        }
        unsafe {
            write_volatile((TRNG_POOL + 8) as *mut u64, drawn as u64);
            write_volatile(TRNG_POOL as *mut u64, TRNG_POOL_MAGIC);
            asm!("dsb sy");
        }
        let (mut hd, mut hs) = ([0u8; 16], [0u8; 16]);
        super::pstore::log(&[b"ferros hv: jump -- TRNG pool: ", super::pstore::hex(drawn as u64, &mut hd), b" words, last status ", super::pstore::hex(status, &mut hs), b"\n"]);
        step(0xA3);
        // The cluster watchdogs re-armed (`arm_watchdogs`, `JUMP_WDT_COUNT`): Android's daemon ran them with its own timeout, and between the freeze and ferros's `arm_safety` (the cache clean, the copy, ferros's first steps with the MMU off) that timeout ran out on some jumps: the APC watchdog before ferros had rotated its notes (the eleventh and fourteenth jumps, 2026-11-01). Stopping them instead left a failed jump hung for good, killswitch and all (the sixteenth jump). ferros re-arms them the same way.
        // The jump into the seed has not run to its end on a device (2026-12-12: the first try froze about 45 s and reset).
        arm_watchdogs();
        step(1);
        // That re-arm is the last pet before ferros's own arm_safety: stamped for it in the ramoops page (kernel platform.rs HANDOVER_STAMP, G#FD60_02C0: the counter, then the kind 'J'), so the jump's unpetted stretch is measured (WDT_HANDOVER_US, the watchdog window's size, 2026-11-05).
        unsafe {
            write_volatile(0xFD60_02C0 as *mut u64, crate::ticks());
            write_volatile(0xFD60_02C8 as *mut u64, b'J' as u64);
            asm!("dc civac, {a}", "dsb sy", a = in(reg) 0xFD60_02C0u64);
        }
        // The jump is a killswitch (owner, 2026-11-04: "if it's mid command, hit it on the fucking head with a crowbar"): every bus master Android left running behind an always-on S2MPU is cut off from all memory before ferros is copied in — hsi1 (PCIe ch0, the modem), hsi2 (UFS and WiFi: ferros's own fence opens UFS's window again as it brings the link up), misc (its DMA engines). Masters behind the S2MPUs inside power domains (the GPU, codecs, the camera chain, the TPU) are stopped by ferros cutting those domains on its first pass (pd.rs), not here: a register access to a domain that is down hangs the bus. cpucl0's too: it guards the CoreSight system's master, not the cores (proven on the running device).
        for &s in &DENY_AT_JUMP {
            let r = s2mpu_deny_all(s);
            super::pstore::log(&[if r { b"ferros hv: jump -- an S2MPU denied all\n" as &[u8] } else { b"ferros hv: jump -- an S2MPU did not take deny-all\n" }]);
        }
        step(0x11);
        // The EL3 poison rule (ferros_kernel display.rs): a CPU access to DECON with the DPU's power domains down returns 0 and leaves the next EL3 SMC_CMD_PRIV_REG call hanging forever. Android powers the DPU down between frames whenever the screen is still (DECON hibernation), so a jump at such a moment poisoned EL3 here and ferros's first firmware call after it never returned (2026-11-03: the jumps that froze at a TRNG call or lost a core at its first firmware call). The domains read through EL3 first (DPUB, DPUF0, DPUF1: CONFIGURATION, the on request, and STATUS at +4, both bit 0; the request alone reads on while a domain is still powering up), read plainly (the PMU is readable non-secure; EL3's PRIV_REG read of a STATUS register does not return it); DECON and the display SysMMUs are touched only when all three are on.
        let dpu_on = [0x1546_1D00usize, 0x1546_1D80, 0x1546_1E00].iter().all(|&a| rd(a) & 1 == 1 && rd(a + 4) & 1 == 1);
        super::pstore::log(&[if dpu_on { b"ferros hv: jump -- DPU powered\n" as &[u8] } else { b"ferros hv: jump -- DPU powered DOWN (Android's hibernation): DECON left alone\n" }]);
        // No frame may be in flight when translation goes off: the second jump switched the display SysMMUs off under a running scanout, the engine fetched Android's IOVAs as physical addresses, and the interconnect stalled until the APM watchdog reset the device (ferros left no notes). Trigger masked first, then 1/16 s, longer than a frame at 60 Hz.
        if dpu_on {
            let t = rd(DECON0_TRIG_CON);
            wr(DECON0_TRIG_CON, (t & !1) | (1 << 4));
        }
        let (t1, _) = now();
        while now().0.wrapping_sub(t1) < f >> 4 {
            kill_check();
        }
        if dpu_on {
            crowbar_layers(f);
        }
        step(2);
        gic_quiet();
        step(3);
        flush_all();
        step(4);
        kill_check();
        copy64(JUMP_IMAGE, FERROS_LINK, len);
        step(5);
        let bc = read_count(22) as usize;
        for k in 0..bc {
            unsafe { write_volatile((LOW_BOOTCONFIG + k) as *mut u8, read_volatile((JUMP_BOOTCONFIG + k) as *const u8)) };
        }
        for &s in DPU_SYSMMUS.iter().filter(|_| dpu_on) {
            let n = (rd(s + 0x100) & 0x1F) as usize;
            for vm in 0..n {
                let c = s + 0x8000 + vm * 0x1000;
                wr(c, rd(c) & !1);
            }
        }
        unsafe {
            write_volatile(super::gate::GATE_MARK_ADDR as *mut u64, super::gate::GATE_MARK);
            write_volatile((super::gate::GATE_MARK_ADDR + 8) as *mut u64, 6);
            asm!("dsb sy");
        }
        // ferros starts on this core, the hv's own: no PSCI CPU_ON. Starting core 0 again after Android had it hung in the secure firmware on some jumps (step 6 reached, the call never returned, the APM watchdog: the seventeenth jump), as if core 0 had gone off mid-way through an idle transition with the power-management firmware. This core is running at EL2 with its caches clean; its interface is quieted and EL2 put back as a fresh core finds it (HCR_EL2 RW only), then it branches to ferros's entry with the kept device tree in x0. ferros has no tie to core 0: its kernel moves to the X3.
        // The kept image is the seed since 2026-12-11, and the seed's Rust uses the SIMD registers from its first function on (its build target has them: over a thousand such instructions in the seed of 2026-12-12).
        // CPTR_EL2 on this core was whatever EL3 left at its CPU_ON or its last wake from c2: the hv writes it on every core it hands to Linux (`configure_el2`) and never wrote it here, since the hv's own code is built without floating point. With TFP set there the seed's first SIMD instruction traps at EL2 and the seed stops at its crash stage.
        // Set as on the other cores (the E2H = 0 layout, which the HCR write before it selects), and what was found is in `JUMP_WORDS` word 3. The seed clears TFP itself too (seed/src/main.rs, the stub).
        kill_check();
        jump_word(5, watchdog_word());
        jump_word(6, rd(GPA4_DAT) as u64 | (rd(GPA6_DAT) as u64) << 32);
        step(6);
        unsafe {
            asm!("msr s3_0_c12_c12_7, xzr", "isb"); // ICC_IGRPEN1_EL1 off: ferros sets its own
            asm!("msr hcr_el2, {h}", "isb", h = in(reg) 1u64 << 31);
            asm!("msr cptr_el2, {v}", "isb", v = in(reg) 0x32FFu64);
            asm!("br {e}", e = in(reg) super::_ferros_go as *const () as u64, in("x0") JUMP_DTB as u64, options(noreturn));
        }
    }

    /// Returns true for power + volume up: the jump, made once this interrupt is completed (an interrupt left active would never reach ferros).
    fn handle(id: u32) -> bool {
        let Some(&(_, eint, pin, proxy)) = KEYS.iter().find(|k| k.0 == id) else {
            if id != STOP_INTID {
                stat(14, 1);
            }
            return false;
        };
        let (power, down, up) = (pressed(GPA4_DAT, 0), pressed(GPA4_DAT, 1), pressed(GPA6_DAT, 2));
        if down && up {
            stat(11, 1);
            super::chord::power_off();
        }
        // The pend bit holds the level line up; cleared here, before the EOI, or the interrupt would be taken again at once. Linux's own ack of the same bit, when it handles the proxy, finds it clear.
        wr(EINT_PEND + eint, 1 << pin);
        // The chord's edge is not forwarded: Android never sees it.
        if power && up {
            stat(10, 1);
            return true;
        }
        wr(GICD + 0x200 + (proxy as usize / 32) * 4, 1 << (proxy % 32));
        unsafe { asm!("dsb sy") };
        stat(5, 1);
        false
    }

    /// This core's CPU_INFORM word in the PMU (zuma flexpmu_cal_cpu_zuma.h: G#1546_0860 + 4 x core), written through EL3 (PRIV_REG, option 1 = write) as Linux's cpupm does around every c2.
    const CPU_INFORM: u64 = 0x1546_0860 + (MPIDR >> 8) * 4;
    const INFORM_C2: u64 = 1;
    /// zuma's and akita's c2, the DTs' `arm,psci-suspend-param`: PSCI's original format, state type 1 (power down) at the core's level.
    const C2_STATE: u64 = 0x1_0000;
    /// Set once EL3 answers CPU_SUSPEND with an error: the core then waits in plain `wfi` as before, with no call per wait.
    static mut C2_REFUSED: bool = false;
    /// Set just before the power-down, so the warm boot at `_hvcore` that follows knows it is a wake, not a start.
    static mut FROM_C2: bool = false;

    /// The wait between interrupts, powered down as Linux's idle cores are (owner, 2026-11-24: the 8a's battery under the hv).
    /// In plain `wfi` this core stays powered and clocked at EL2 forever, while Linux's cpupm counts it offline and asks the SoC for SICD whenever its own eight are idle: SICD and the cluster's shared logic need every core powered down, so they were never reached while Android was awake.
    /// The key SPIs and the stop line still reach it: the redistributor's wake request powers the core up, EL3 warm-boots it at `_hvcore`, and `hv_core_main` sets up again and reads the interrupt that woke it.
    /// On success the call never returns; it returns only when EL3 refused it or the power-down was abandoned for an interrupt already pending.
    fn idle() {
        if unsafe { read_volatile(&raw const C2_REFUSED) } {
            unsafe { asm!("wfi") };
            return;
        }
        super::susp(12, 1, true);
        unsafe { write_volatile(&raw mut FROM_C2, true) };
        smc(0x8200_0504, CPU_INFORM, 1, INFORM_C2);
        let r = smc(0xC400_0001, C2_STATE, super::_hvcore as *const () as u64, 0);
        // The hint is cleared at once: a core left with it dies at its next plain `wfi` with nothing saved (POWER.md, deep idle).
        smc(0x8200_0504, CPU_INFORM, 1, 0);
        unsafe { write_volatile(&raw mut FROM_C2, false) };
        super::susp(14, r, false);
        if r != 0 {
            super::susp(13, 1, true);
            unsafe { write_volatile(&raw mut C2_REFUSED, true) };
            super::pstore::log(&[b"\nferros hv: hvcore -- CPU_SUSPEND refused, the core waits in wfi\n"]);
        }
    }

    fn off_now() -> ! {
        // The stop line is taken back first: `stop` raised it to wake this core, and the loop sees STOP before it reads the interface, so the line stayed pending, enabled and routed to a core that is off.
        // A pending interrupt for a core that is off is a wake request to the power controller: the suspend Linux is about to ask for has a reason to end before it starts (HV.md: "Resume caused by sleep abort (by tf-a or acpm)").
        wr(GICD + 0x280 + (STOP_INTID as usize / 32) * 4, 1 << (STOP_INTID % 32)); // GICD_ICPENDR
        unsafe { asm!("dsb sy") };
        // C2 hint first, as `park` and Linux's offline do.
        smc(0x8200_0504, CPU_INFORM, 1, INFORM_C2);
        unsafe {
            asm!("msr s3_0_c12_c12_7, xzr", "isb"); // ICC_IGRPEN1_EL1
            asm!("smc #0", in("x0") 0x8400_0002u64);
        }
        loop {
            unsafe { asm!("wfe") };
        }
    }

    #[unsafe(no_mangle)]
    extern "C" fn hv_core_main() -> ! {
        unsafe {
            let s: u64;
            asm!("mrs {v}, sctlr_el2", v = out(reg) s);
            asm!("msr sctlr_el2, {v}", "ic iallu", "dsb sy", "isb", v = in(reg) s | (1 << 12));
            asm!("msr vbar_el2, {v}", "isb", v = in(reg) super::hv_vectors as *const () as u64);
            // RW, and physical IRQ/FIQ/SError to EL2: with PSTATE.I masked they are never taken, but WFI wakes on them and the loop reads the interface.
            asm!("msr hcr_el2, {h}", "isb", h = in(reg) (1u64 << 31) | (1 << 5) | (1 << 4) | (1 << 3));
            asm!("msr s3_4_c12_c9_5, {v}", "isb", v = in(reg) 0x9u64); // ICC_SRE_EL2: SRE | Enable
        }
        // A warm boot out of `idle`'s c2 is not a start: the hint goes back to 0 first, as Linux's cpupm clears it on every exit, and the key lines' routing in the distributor (written once per start) is left alone.
        let woke = unsafe { read_volatile(&raw const FROM_C2) };
        if woke {
            unsafe { write_volatile(&raw mut FROM_C2, false) };
            smc(0x8200_0504, CPU_INFORM, 1, 0);
            super::susp(15, 1, true);
        } else {
            stat(3, 1);
        }
        let Some(gicr) = my_gicr() else {
            set(13, 0xFF);
            super::pstore::log(&[b"\nferros hv: hvcore -- no redistributor for core 3, off\n"]);
            off_now();
        };
        set(13, ((gicr - GICR) / GICR_STRIDE) as u64);
        // The redistributor awake (ProcessorSleep clear, then ChildrenAsleep clear): EL3's CPU_ON normally leaves it so; waited on for at most 2^20 reads, since a frame that never answers must not stop the core before it reports.
        wr(gicr + 0x14, rd(gicr + 0x14) & !(1 << 1));
        for _ in 0..(1 << 20) {
            if rd(gicr + 0x14) & (1 << 2) == 0 {
                break;
            }
        }
        unsafe {
            asm!("msr s3_0_c4_c6_0, {v}", v = in(reg) 0xF0u64); // ICC_PMR_EL1
            asm!("msr s3_0_c12_c12_3, xzr"); // ICC_BPR1_EL1
            asm!("msr s3_0_c12_c12_4, xzr"); // ICC_CTLR_EL1: EOImode 0, EOI drops priority and deactivates
            asm!("msr s3_0_c12_c12_7, {v}", "isb", v = in(reg) 1u64); // ICC_IGRPEN1_EL1
        }
        for id in KEYS.iter().map(|k| k.0).chain([STOP_INTID]).filter(|_| !woke) {
            let n = id as usize;
            unsafe { write_volatile((GICD + 0x6000 + n * 8) as *mut u64, MPIDR) };
            let pr = GICD + 0x400 + (n & !3);
            wr(pr, (rd(pr) & !(0xFF << ((n & 3) * 8))) | (0x80 << ((n & 3) * 8)));
            wr(GICD + 0x100 + (n / 32) * 4, 1 << (n % 32));
        }
        unsafe { asm!("dsb sy") };
        if read_count(3) == 1 {
            super::pstore::log(&[b"\nferros hv: hvcore -- core 3 up, keys routed to it\n"]);
        }
        loop {
            if unsafe { read_volatile(&raw const STOP) } {
                off_now();
            }
            let iar: u64;
            unsafe { asm!("mrs {v}, s3_0_c12_c12_0", v = out(reg) iar) }; // ICC_IAR1_EL1
            let id = (iar & 0xFF_FFFF) as u32;
            if (1020..1024).contains(&id) {
                stat(6, 1);
                idle();
                continue;
            }
            stat(4, 1);
            set(12, id as u64);
            let go = handle(id);
            unsafe { asm!("msr s3_0_c12_c12_1, {v}", "isb", v = in(reg) iar) }; // ICC_EOIR1_EL1
            if go {
                jump();
            }
        }
    }

    fn read_count(i: usize) -> u64 {
        unsafe { read_volatile((STATS + i * 8) as *const u64) }
    }
}

// ---------------------------------------------------------------- the UFS firewall (HV.md M1)
//
// Under FERROS_HV_UFS the host controller's standard registers (zuma-ufs.dtsi reg 0: G#1320_0000, G#200 bytes, alone in their page) are unmapped from Android: every access traps to EL2 and is performed here (the 0x24 handler). At a doorbell write each newly started command is read from Android's list before the device sees it — the UFS DMA has no IOMMU on zuma (dma-coherent, no iommus), so the list's addresses are physical.
// This first build only counts (2026-11-01: measure before the firewall refuses anything): what Android writes where, in a normal day's use. The counters live in the ramoops result block, which survives a warm reset: `adb reboot` back to ferros, then `bridge read FD600E00 80`.

const UFS_HCI: u64 = 0x1320_0000;
const UTRLBA: u64 = 0x50;
const UTRLBAU: u64 = 0x54;
const UTRLDBR: u64 = 0x58;
/// LU0's protected runs, from this device's GPT (read 2026-11-01): each slot's boot chain, boot_* to pvmfw_* (boot, init_boot, vendor_boot, vendor_kernel_boot, dtbo, the three vbmetas, pvmfw); and the ferros partition (the vault). 4 KiB blocks.
const BOOT_CHAIN: [(u64, u64); 2] = [(153_478, 209_077), (260_278, 315_877)];
const FERROS_PART: (u64, u64) = (28_881_920, 62_436_346);
/// frp's last block: its final byte is "OEM unlocking allowed" (Android's persistent data block), read G#01 on 2026-11-01.
const FRP_TAIL: u64 = 37_253;
/// Pixel's PRDT entry: the standard 16 bytes and 112 of inline-encryption fields (ufs-pixel-crypto.c `pixel_ufs_prdt_entry`); des3 bit 31 enables encryption, its low 18 bits are the byte count less one.
const PRDT_ENTRY: u64 = 128;
const PRDT_CRYPTO: u32 = 1 << 31;
/// The counters (u64 words from G#FD60_0E00; 34 commands shadowed, 35 completions copied back, 36 commands not started because they could not be shadowed): 0 magic, 1 traps, 2 commands, 3 reads, 4 writes, 5 boot-chain writes, 6 the last one (lun << 56 | lba), 7 ferros-partition writes, 8 frp-tail writes, 9 of them changing the unlock byte, 10 of them with encryption on, 11 UNMAPs, 12 UNMAPs on LU0, 13 writes to LU1-3, 14 writes to well-known LUNs, 15 WRITE BUFFER (firmware), 16 other opcodes, 17 the last other (lun << 56 | opcode), 18 commands whose list, descriptor or data was outside DRAM, 19 UNMAP descriptors reaching a boot chain, 20 the ferros partition, 21 UNMAP descriptors, 22 UNMAP lists unreadable, 23 writes to LU3 (devinfo), 24 writes to LU1/LU2 (the bootloaders). Refused (the firewall, 2026-11-01): 30 writes, 31 UNMAP ranges emptied, 32 queries, 33 the last refused (lun << 56 | lba for a write, G#51 << 56 | opcode << 8 | idn for a query).
const UFS_STATS: usize = 0xFD60_0E00;
const UFS_MAGIC: u64 = 0x5546_5346_5731_0000; // "UFSFW1"

fn ufs_stat(i: usize, add: u64) {
    unsafe {
        let p = (UFS_STATS + 8 * i) as *mut u64;
        write_volatile(p, read_volatile(p).wrapping_add(add));
        asm!("dc civac, {a}", "dsb sy", a = in(reg) p as u64);
    }
}

fn ufs_set(i: usize, v: u64) {
    unsafe {
        let p = (UFS_STATS + 8 * i) as *mut u64;
        write_volatile(p, v);
        asm!("dc civac, {a}", "dsb sy", a = in(reg) p as u64);
    }
}

/// Called once, while stage 2 is built: the counters zeroed and stamped, the page unmapped.
unsafe fn ufs_arm() {
    for i in 0..40 {
        ufs_set(i, 0);
    }
    ufs_set(0, UFS_MAGIC);
    stage2_unmap(UFS_HCI);
}

fn rd32(pa: u64) -> u32 {
    unsafe { read_volatile(pa as *const u32) }
}

/// Clean and invalidate the lines over [pa, pa + len) to the point of coherency. Android builds its UFS commands in cacheable memory (the host controller is dma-coherent), and the hv reads and rewrites them with its MMU off: without this a read could see DRAM behind a dirty line, and a rewrite could be overwritten by that line's eviction or missed by the device's snoop of a stale copy.
fn civac(pa: u64, len: u64) {
    let mut a = pa & !63;
    while a < pa + len {
        unsafe { asm!("dc civac, {a}", a = in(reg) a) };
        a += 64;
    }
    unsafe { asm!("dsb sy") };
}

/// Write `v` over Android's byte at `pa` (a command it built), coherently.
fn poke8(pa: u64, v: u8) {
    civac(pa, 1);
    unsafe { write_volatile(pa as *mut u8, v) };
    civac(pa, 1);
}

// Shadow command lists (FERROS_HV_SHADOW; HV.md, "The UFS firewall refuses", the check-to-fetch window): the controller fetches every transfer request and its command descriptor from memory the hv owns and Android cannot write. At a doorbell each new command is copied out of Android's list into the shadow (its UTRD, its UCD with the command UPIU, the response area and the PRDT; an UNMAP's parameter list too, since the firewall reads it), the copy is checked and rewritten as before, and the device sees only the copy. The data buffers stay Android's: the firewall judges commands, not data. When Android reads any of the controller's registers (its completion path reads the interrupt status and the doorbell before it looks at a result), every started command that the doorbell no longer shows is copied back: the UTRD's overall command status and the response UPIU, into Android's own structures. Android's writes of the list base are kept and answered back to it, while the real register holds the shadow list.
const SH_SLOTS: usize = 32;
/// A shadow UCD: the command UPIU and the response UPIU at Linux's 512 bytes each, then up to 128 PRDT entries of Pixel's 128 bytes.
const SH_UCD: usize = 512 + 512 + 128 * PRDT_ENTRY as usize;
#[repr(C, align(1024))]
struct ShUtrl([u8; SH_SLOTS * 32]);
#[repr(C, align(128))]
struct ShUcd([u8; SH_SLOTS * SH_UCD]);
#[repr(C, align(4096))]
struct ShData([u8; SH_SLOTS * 4096]);
static mut SH_UTRL: ShUtrl = ShUtrl([0; SH_SLOTS * 32]);
static mut SH_UCDS: ShUcd = ShUcd([0; SH_SLOTS * SH_UCD]);
static mut SH_DATA: ShData = ShData([0; SH_SLOTS * 4096]);
/// Android's list base as it wrote it (low and high words), answered back on reads.
static mut SH_ANDROID_UTRL: [u32; 2] = [0; 2];
/// The slots in flight through the shadow, and for each Android's UTRD and UCD and the response UPIU's offset and length in bytes.
static mut SH_STARTED: u32 = 0;
static mut SH_BACK: [(u64, u64, u64, u64); SH_SLOTS] = [(0, 0, 0, 0); SH_SLOTS];

fn sh_utrd(slot: usize) -> u64 {
    (&raw const SH_UTRL) as u64 + slot as u64 * 32
}
fn sh_ucd(slot: usize) -> u64 {
    (&raw const SH_UCDS) as u64 + (slot * SH_UCD) as u64
}

/// A copy with the MMU off (every access a device access, so as few as possible): words where both ends and the length allow, bytes otherwise.
fn copy_bytes(dst: u64, src: u64, n: u64) {
    if (dst | src | n) & 7 == 0 {
        for k in (0..n).step_by(8) {
            unsafe { write_volatile((dst + k) as *mut u64, read_volatile((src + k) as *const u64)) };
        }
    } else {
        for k in 0..n {
            unsafe { write_volatile((dst + k) as *mut u8, read_volatile((src + k) as *const u8)) };
        }
    }
}

/// Android's write of the list base: kept, and the shadow list's half written instead. Returns the value for the real register.
unsafe fn ufs_shadow_base(hi: bool, v: u32) -> u32 {
    unsafe { SH_ANDROID_UTRL[hi as usize] = v };
    let base = (&raw const SH_UTRL) as u64;
    if hi { (base >> 32) as u32 } else { base as u32 }
}

/// Slot `slot`'s command copied from Android's UTRD at `utrd` into the shadow: false when it cannot be (an address outside DRAM, a PRDT longer than the shadow holds, an UNMAP list longer than a page), and the command is then not started. WHY/PROOF the DRAM checks: every address is Android's, external input.
unsafe fn ufs_shadow(slot: usize, utrd: u64) -> bool {
    if !in_dram(utrd) || !in_dram(utrd + 31) {
        return false;
    }
    civac(utrd, 32);
    let ucd = ((rd32(utrd + 0x14) as u64) << 32 | rd32(utrd + 0x10) as u64) & !0x7F;
    let w6 = rd32(utrd + 0x18);
    let w7 = rd32(utrd + 0x1C);
    let (resp_len, resp_off) = ((w6 & 0xFFFF) as u64 * 4, (w6 >> 16) as u64 * 4);
    let (prdtl, prdto) = ((w7 & 0xFFFF) as u64, (w7 >> 16) as u64 * 4);
    // What the device will read or write of the UCD: the command UPIU from 0, the response area, the PRDT.
    let mut ucd_len = 512u64;
    if resp_off + resp_len > ucd_len {
        ucd_len = resp_off + resp_len;
    }
    if prdtl > 0 && prdto + prdtl * PRDT_ENTRY > ucd_len {
        ucd_len = prdto + prdtl * PRDT_ENTRY;
    }
    if ucd_len > SH_UCD as u64 || !in_dram(ucd) || !in_dram(ucd + ucd_len - 1) {
        return false;
    }
    civac(ucd, ucd_len);
    let (su, sc) = (sh_utrd(slot), sh_ucd(slot));
    copy_bytes(su, utrd, 32);
    // The command UPIU and the PRDT; the response area is the device's to write, so it stays as the shadow has it.
    copy_bytes(sc, ucd, 512);
    if prdtl > 0 {
        copy_bytes(sc + prdto, ucd + prdto, prdtl * PRDT_ENTRY);
    }
    unsafe {
        write_volatile((su + 0x10) as *mut u32, sc as u32);
        write_volatile((su + 0x14) as *mut u32, (sc >> 32) as u32);
    }
    // An UNMAP's parameter list: the device reads it from the data buffer after the check, so the buffer is shadowed too (the first PRDT entry's, at most a page).
    let is_cmd = unsafe { read_volatile(sc as *const u8) } & 0x3F == 0x01;
    if is_cmd && unsafe { read_volatile((sc + 16) as *const u8) } == 0x42 && prdtl > 0 {
        let ent = sc + prdto;
        let addr = (rd32(ent + 4) as u64) << 32 | rd32(ent) as u64;
        let size = (rd32(ent + 12) & 0x3_FFFF) as u64 + 1;
        if size > 4096 || !in_dram(addr) || !in_dram(addr + size - 1) {
            return false;
        }
        let sd = (&raw const SH_DATA) as u64 + slot as u64 * 4096;
        civac(addr, size);
        copy_bytes(sd, addr, size);
        unsafe {
            write_volatile(ent as *mut u32, sd as u32);
            write_volatile((ent + 4) as *mut u32, (sd >> 32) as u32);
        }
    }
    unsafe {
        SH_BACK[slot] = (utrd, ucd, resp_off, resp_len);
        SH_STARTED |= 1 << slot;
    }
    ufs_stat(34, 1);
    true
}

/// Every started command the doorbell no longer shows: its overall command status (UTRD word 2) and its response UPIU copied back to Android's structures, coherently.
unsafe fn ufs_sync() {
    let started = unsafe { SH_STARTED };
    if started == 0 {
        return;
    }
    let db = read_volatile((UFS_HCI + UTRLDBR) as *const u32);
    let mut done = started & !db;
    while done != 0 {
        let slot = done.trailing_zeros() as usize;
        done &= done - 1;
        let (utrd, ucd, resp_off, resp_len) = unsafe { SH_BACK[slot] };
        let (su, sc) = (sh_utrd(slot), sh_ucd(slot));
        civac(utrd + 8, 4);
        unsafe { write_volatile((utrd + 8) as *mut u32, read_volatile((su + 8) as *const u32)) };
        civac(utrd + 8, 4);
        if resp_len > 0 {
            civac(ucd + resp_off, resp_len);
            copy_bytes(ucd + resp_off, sc + resp_off, resp_len);
            civac(ucd + resp_off, resp_len);
        }
        unsafe { SH_STARTED &= !(1 << slot) };
        ufs_stat(35, 1);
    }
}

/// A doorbell write of `bits`: each command it starts that was not already running, read from Android's list (before the real write reaches the device). Returns the bits to ring: all of them, or with shadow lists only those whose command could be copied into the shadow (one that could not be is never started, and Android sees it time out).
unsafe fn ufs_doorbell(bits: u32) -> u32 {
    let running = read_volatile((UFS_HCI + UTRLDBR) as *const u32);
    let list = if cfg!(hv_shadow) { (SH_ANDROID_UTRL[1] as u64) << 32 | SH_ANDROID_UTRL[0] as u64 } else { (read_volatile((UFS_HCI + UTRLBAU) as *const u32) as u64) << 32 | read_volatile((UFS_HCI + UTRLBA) as *const u32) as u64 };
    let mut ring = bits;
    let mut new = bits & !running;
    while new != 0 {
        let slot = new.trailing_zeros() as u64;
        new &= new - 1;
        if cfg!(hv_shadow) {
            if ufs_shadow(slot as usize, list + slot * 32) {
                ufs_command(sh_utrd(slot as usize));
            } else {
                ufs_stat(36, 1);
                ring &= !(1 << slot);
            }
        } else {
            ufs_command(list + slot * 32);
        }
    }
    ring
}

/// One command: its UTRD at `utrd`, its UCD (command UPIU, then the PRDT) where the UTRD says. WHY/PROOF the DRAM checks: every address here is Android's, external input; a read outside DRAM could land on a device register or a hole (an SError at EL2).
unsafe fn ufs_command(utrd: u64) {
    ufs_stat(2, 1);
    if !in_dram(utrd) || !in_dram(utrd + 31) {
        ufs_stat(18, 1);
        return;
    }
    civac(utrd, 32);
    let ucd = ((rd32(utrd + 0x14) as u64) << 32 | rd32(utrd + 0x10) as u64) & !0x7F;
    let w7 = rd32(utrd + 0x1C);
    // UTRD word 7: the PRDT's length in entries (low 16 bits, `prd_table_length`) and its offset into the UCD in dwords (high 16, `prd_table_offset`); zuma's DT sets `fixed-prdt-req_list-ocs`, so not the Exynos byte-granular form. Read the other way round until 2026-11-01, which put every PRDT walk in the wrong place (the 1 KiB offset, past the 512-byte command and response UPIUs, read as a length of 256).
    let (prdtl, prdto) = ((w7 & 0xFFFF) as u64, (w7 >> 16) as u64 * 4);
    if !in_dram(ucd) || !in_dram(ucd + 31) {
        ufs_stat(18, 1);
        return;
    }
    let b = |o: u64| read_volatile((ucd + o) as *const u8);
    civac(ucd, 64);
    // A query (transaction type G#16): the writes that change how the device boots or is provisioned are refused by naming an IDN that does not exist (G#FF), so the device answers "invalid IDN" and Android sees the write fail: WRITE DESCRIPTOR (opcode 2: re-provisioning, the LU layout), WRITE ATTRIBUTE (4) of bBootLunEn (IDN 0: which boot LU, and so which slot, the ROM boots; the OTA engine's switch) or bConfigDescrLock (G#B: locks the configuration for good), and SET or TOGGLE FLAG (6, 8) of fPermanentWPEn (2: write protection that never clears). Everything else (reads, power modes, background ops, purge) passes.
    if b(0) & 0x3F == 0x16 {
        let (opcode, idn) = (b(12), b(13));
        let refuse = opcode == 0x02 || (opcode == 0x04 && (idn == 0x00 || idn == 0x0B)) || ((opcode == 0x06 || opcode == 0x08) && idn == 0x02);
        if refuse {
            poke8(ucd + 13, 0xFF);
            ufs_stat(32, 1);
            ufs_set(33, 0x51 << 56 | (opcode as u64) << 8 | idn as u64);
        }
        return;
    }
    // Otherwise a command UPIU only (transaction type 1): NOPs and task management carry no SCSI command.
    if b(0) & 0x3F != 0x01 {
        return;
    }
    let lun = b(2) as u64;
    let cdb = ucd + 16;
    let c = |i: u64| read_volatile((cdb + i) as *const u8) as u64;
    let op = c(0);
    let (lba, len) = match op {
        0x2A => ((c(2) << 24) | (c(3) << 16) | (c(4) << 8) | c(5), (c(7) << 8) | c(8)),
        0x8A => ((0..8).fold(0, |a, i| a << 8 | c(2 + i)), (0..4).fold(0, |a, i| a << 8 | c(10 + i))),
        0x28 | 0x88 => {
            ufs_stat(3, 1);
            return;
        }
        0x42 => {
            ufs_stat(11, 1);
            if lun == 0 {
                ufs_stat(12, 1);
                ufs_unmap(ucd, prdto, prdtl);
            }
            return;
        }
        0x3B => {
            // WRITE BUFFER (firmware download into the flash's controller): refused by naming a reserved mode (byte 1 = G#1F), which the device answers ILLEGAL REQUEST, invalid field in CDB, before any data moves. Never seen from Android in a day's use (2026-11-01 measurement).
            ufs_stat(15, 1);
            poke8(cdb + 1, 0x1F);
            ufs_stat(30, 1);
            ufs_set(33, lun << 56 | 0x3B);
            return;
        }
        // TEST UNIT READY, INQUIRY, MODE SENSE/SELECT, START STOP, READ CAPACITY, SYNCHRONIZE CACHE, REPORT LUNS, SECURITY PROTOCOL IN/OUT (RPMB), READ BUFFER: no data reaches the flash's blocks.
        0x00 | 0x03 | 0x12 | 0x15 | 0x55 | 0x1A | 0x5A | 0x1B | 0x25 | 0x9E | 0x35 | 0x91 | 0xA0 | 0xA2 | 0xB5 | 0x3C => return,
        _ => {
            ufs_stat(16, 1);
            ufs_set(17, lun << 56 | op);
            return;
        }
    };
    // A zero-length write moves no data.
    if len == 0 {
        return;
    }
    ufs_stat(4, 1);
    if lun & 0x80 != 0 {
        ufs_stat(14, 1);
        return;
    }
    if lun != 0 {
        ufs_stat(13, 1);
        ufs_stat(if lun == 3 { 23 } else { 24 }, 1);
        // LU1 and LU2 are the bootloader's two copies (bl1, pbl, bl2, abl and the rest): Android writes them only to update the bootloader, into the copy it does not run. LU3 (devinfo, the slots' retries and flags) stays writable: refusing it (the owner's list, 2026-10-28) made vold's MarkBootSuccessful fail, and Android rebooted itself every boot ("Checkpoint commit failed", 2026-11-01). A rule that lets Android mark its own slot but not ferros's is open.
        if lun == 1 || lun == 2 {
            refuse_write(cdb, op, lun, lba);
        }
        return;
    }
    let end = lba + len - 1;
    let hits = |r: (u64, u64)| lba <= r.1 && end >= r.0;
    if BOOT_CHAIN.iter().any(|&r| hits(r)) {
        ufs_stat(5, 1);
        ufs_set(6, lun << 56 | lba);
    }
    if hits(FERROS_PART) {
        ufs_stat(7, 1);
    }
    if BOOT_CHAIN.iter().any(|&r| hits(r)) || hits(FERROS_PART) {
        refuse_write(cdb, op, lun, lba);
        return;
    }
    if hits((FRP_TAIL, FRP_TAIL)) {
        ufs_stat(8, 1);
        // The unlock byte: the write's byte at (FRP_TAIL - lba) blocks + G#FFF.
        match data_byte(ucd, prdto, prdtl, (FRP_TAIL - lba) * 4096 + 0xFFF) {
            Some((v, crypto)) => {
                if crypto {
                    ufs_stat(10, 1);
                }
                if v != 0x01 {
                    ufs_stat(9, 1);
                }
            }
            None => ufs_stat(18, 1),
        }
    }
}

/// Refuse a WRITE(10) or WRITE(16) by moving its LBA past the end of any LU (G#FFFF_0000, G#FFFF_FFFF_FFFF_0000): the device answers ILLEGAL REQUEST, LBA out of range, before any data moves, and Android sees an ordinary I/O error (no faked completion, no host reset). The firewall's refusal (owner, 2026-11-01: no reflash without the handle; the OTA engine writes the inactive slot, which is ferros's, and switches the boot LU). Android can still change the command between this check and the device's fetch (it lives in Android's memory): the shadow lists close that, later.
unsafe fn refuse_write(cdb: u64, op: u64, lun: u64, lba: u64) {
    let n = if op == 0x2A { 4 } else { 8 };
    for i in 0..n {
        poke8(cdb + 2 + i, if i + 2 < n { 0xFF } else { 0x00 });
    }
    ufs_stat(30, 1);
    ufs_set(33, lun << 56 | lba);
}

/// Byte `at` of a command's data, found by walking its PRDT (`prdtl` entries of PRDT_ENTRY bytes from `prdto` into the UCD), and whether its entry has inline encryption on. None when the walk leaves DRAM or the data is shorter. WHY/PROOF the DRAM checks: Android's addresses, external input.
unsafe fn data_byte(ucd: u64, prdto: u64, prdtl: u64, at: u64) -> Option<(u8, bool)> {
    let (a, crypto) = data_addr(ucd, prdto, prdtl, at)?;
    civac(a, 1);
    Some((read_volatile(a as *const u8), crypto))
}

/// The physical address of byte `at` of a command's data, and whether its PRDT entry has inline encryption on (data_byte's walk). WHY/PROOF the DRAM checks: Android's addresses, external input.
unsafe fn data_addr(ucd: u64, prdto: u64, prdtl: u64, at: u64) -> Option<(u64, bool)> {
    let mut want = at;
    for e in 0..prdtl {
        let ent = ucd + prdto + e * PRDT_ENTRY;
        if !in_dram(ent) || !in_dram(ent + 15) {
            return None;
        }
        civac(ent, 16);
        let addr = (rd32(ent + 4) as u64) << 32 | rd32(ent) as u64;
        let d3 = rd32(ent + 12);
        let size = (d3 & 0x3_FFFF) as u64 + 1;
        if want < size {
            let a = addr + want;
            return in_dram(a).then_some((a, d3 & PRDT_CRYPTO != 0));
        }
        want -= size;
    }
    None
}

/// An UNMAP's ranges, from its parameter list (SBC: an 8-byte header, then 16-byte block descriptors of LBA (8 bytes) and count (4), big-endian; the descriptors' total length in header bytes 2-3): each counted (21), and those reaching a boot chain (19) or the ferros partition (20). LU0 only; a list that cannot be read counts in 22.
unsafe fn ufs_unmap(ucd: u64, prdto: u64, prdtl: u64) {
    let byte = |o: u64| data_byte(ucd, prdto, prdtl, o).map(|v| v.0 as u64);
    let (Some(h2), Some(h3)) = (byte(2), byte(3)) else {
        ufs_stat(22, 1);
        // The first unreadable list, raw, for finding out why (25-29: prdtl, prdto, the first entry's address and des3, the UPIU's expected data length).
        if read_volatile((UFS_STATS + 8 * 25) as *const u64) == 0 {
            let ent = ucd + prdto;
            let ok = in_dram(ent) && in_dram(ent + 15);
            ufs_set(25, prdtl | 1 << 63);
            ufs_set(26, prdto);
            ufs_set(27, if ok { (rd32(ent + 4) as u64) << 32 | rd32(ent) as u64 } else { u64::MAX });
            ufs_set(28, if ok { rd32(ent + 12) as u64 } else { u64::MAX });
            ufs_set(29, u32::from_be(rd32(ucd + 12)) as u64);
        }
        return;
    };
    let n = (h2 << 8 | h3) / 16;
    for d in 0..n {
        let o = 8 + d * 16;
        let mut v = [0u64; 12];
        for (i, x) in v.iter_mut().enumerate() {
            match byte(o + i as u64) {
                Some(b) => *x = b,
                None => {
                    ufs_stat(22, 1);
                    return;
                }
            }
        }
        let lba = v[..8].iter().fold(0, |a, &b| a << 8 | b);
        let cnt = v[8..].iter().fold(0, |a, &b| a << 8 | b);
        ufs_stat(21, 1);
        if cnt == 0 {
            continue;
        }
        let end = lba + cnt - 1;
        let hits = |r: (u64, u64)| lba <= r.1 && end >= r.0;
        if BOOT_CHAIN.iter().any(|&r| hits(r)) {
            ufs_stat(19, 1);
        }
        if hits(FERROS_PART) {
            ufs_stat(20, 1);
        }
        // Refused: the range's block count set to 0, which UNMAP treats as no blocks (SBC), so the rest of the list still trims what it names.
        if BOOT_CHAIN.iter().any(|&r| hits(r)) || hits(FERROS_PART) {
            for i in 0..4 {
                match data_addr(ucd, prdto, prdtl, o + 8 + i) {
                    Some((a, _)) => poke8(a, 0),
                    None => {
                        ufs_stat(22, 1);
                        return;
                    }
                }
            }
            ufs_stat(31, 1);
            ufs_set(33, lba);
        }
    }
}
