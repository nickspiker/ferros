//! Pixel 8 Pro (husky, Tensor G3) platform services shared by both boot paths — the cold boot from ABL and the Linux-shim handoff: the ramoops report block, crumbs, the panic reporter, cluster watchdogs, the EL3 privileged-register call, DSS clean-reboot marking, resets (PSCI, or straight into fastboot), the USB DMA path, and the PT framing helpers.

use core::ptr::{read_volatile, write_volatile};

use ferros_cable::transfer::OutboundTransfer;

/// Result drop inside the ramoops pmsg zone (zuma-rmem ramoops_mem@fd3ff000: console [0xfd3ff000,0xfd5ff000), pmsg [0xfd5ff000,0xfd7ff000)).
/// Unlike the low carveout scratch, this DRAM survives a reset (bootloader preserves ramoops), so the next boot's early initcall can read what ferros left here.
pub const RAMOOPS_RESULT: usize = 0xFD60_0000;
/// Marks a valid ferros result block at RAMOOPS_RESULT. "FeRoUfS1" LE.
pub const RESULT_MAGIC: u64 = 0x3153_6655_6F52_6546;

/// Last crumb stamped by either boot path, so `report_panic` can say how far the run got.
pub static LAST_CRUMB: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Panic → ramoops report + PSCI warm reset (the pixel8 `#[panic_handler]`, both boot paths).
/// Slots (kernel print names): r[3]/0x18 `mbr_sig` := G#EE00 | last crumb; r[1]/0x08 `link_up` := first decimal number in the panic message (e.g. the failed allocation size), 0 if none; r[2]/0x10 := the heap (`heap_word`), all FF if its lock was held; r[4]/0x20 `read..verify` := line (u32 LE) + column byte; r[5]/0x28 `wrote_ok` := sync exception count; 0xA0 `pattern-readback` := last 8 bytes of the panicking file's path + first 8 bytes of the message.
/// The kernel heap's last refused allocation since boot, if any (ferros_heap kernel.rs `Fail`), in r[6..8]: 0x30 its size | the core it was asked on << 56, 0x38 the return address into whoever asked (`aarch64-linux-gnu-addr2line -e ferros_kernel`), 0x40 the largest free block then | log2 of the alignment << 56. The same, in words, goes to the RAM log (`pstore`) before the reset, and the next boot's flash log names it (`previous_end`).
///
/// Since 2026-11-17 the panic is also on the glass (glass.rs): the report first, so whatever the screen does the next boot has it; then the text into the buffer the DPU scans; then a hold until a press of power or 32 s (`glass::hold`); then the reset.
/// - **One core draws:** the first core to panic claims the screen (`glass::claim`); another core that panics meanwhile parks, and the first one's reset ends it.
/// - **A nested panic** (this core panicking again, in the screen's formatting or drawing) falls straight thru: the report if it was not yet written, then the reset.
/// - **A fault** while the screen is up resets at once (main.rs `.Lexc_glass_reset`).
/// - **Nothing else pets the watchdogs** from the claim on (`starve_watchdogs`): the hold pets them itself, so a hang anywhere, the screen's own included, resets within the watchdog's second.
/// - **The kernel lock** is taken if it is free, once, never waited for (`process::seize_for_panic`): every syscall then stops at the lock, so the display server cannot flip or redraw over the text; a lock this or another core holds is left as it is.
/// - No allocation and no wait on any lock anywhere on the way.
pub fn report_panic(info: &core::panic::PanicInfo) -> ! {
    let core = {
        let mpidr: u64;
        unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
        (mpidr >> 8) & 0xF
    };
    match crate::glass::claim(core + 1) {
        Ok(()) => {}
        Err(c) if c == core + 1 => {
            if !REPORTED.load(core::sync::atomic::Ordering::Acquire) {
                record_panic(info, core);
            }
            panic_reset()
        }
        Err(_) => loop {
            unsafe { core::arch::asm!("wfe") };
        },
    }
    starve_watchdogs();
    crate::process::seize_for_panic();
    record_panic(info, core);
    REPORTED.store(true, core::sync::atomic::Ordering::Release);
    if crate::glass::panic_screen(info, core, LAST_CRUMB.load(core::sync::atomic::Ordering::Relaxed)) {
        crate::glass::hold();
    }
    panic_reset()
}

/// The panic's report is in the result block (`record_panic` ran to its end): a nested panic leaves it as it is.
static REPORTED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// PSCI SYSTEM_RESET, warm: the result block survives for the next boot.
/// A waiting SError is taken first, or EL3 would bounce the call (`take_serror`).
fn panic_reset() -> ! {
    take_serror();
    unsafe {
        core::arch::asm!(
            "mov w0, #0x0009",
            "movk w0, #0x8400, lsl #16",
            "smc #0",
            options(nomem, nostack, noreturn),
        );
    }
}

/// The panic into the ramoops result block (the slots above) and the heap's refusal into the RAM log, cleaned to DRAM.
fn record_panic(info: &core::panic::PanicInfo, core: u64) {
    let mut head = Buf::<64>::new();
    let _ = core::fmt::write(&mut head, format_args!("{}", info.message()));
    // First decimal run in the message.
    let mut num = 0u64;
    let mut seen = false;
    for &b in &head.buf[..head.n] {
        if b.is_ascii_digit() {
            seen = true;
            num = num.wrapping_mul(10).wrapping_add((b - b'0') as u64);
        } else if seen {
            break;
        }
    }
    let heap = match crate::KERNEL_HEAP.report() {
        Some(r) => heap_word(r.free, r.free_blocks, r.largest),
        None => u64::MAX,
    };
    // The heap's last refusal: what was asked, on which core, for whom, and the largest free block then, which tells fragmentation (the largest under the size with the free bytes over it) from exhaustion. A panic from a refused allocation names it; any other panic carries the last refusal since boot, if there was one.
    let fail = ferros_heap::kernel::LockedTlsf::last_fail();
    if fail.size != 0 {
        let mut text = Buf::<{ 1 << 8 }>::new();
        let _ = core::fmt::write(&mut text, format_args!("kernel heap refused A#{} bytes at alignment A#{} on core A#{}, for G#{:X}; then A#{} in use, A#{} free in A#{} blocks, the largest A#{}; panic: {}\n", fail.size, fail.align, core, fail.caller, fail.in_use, fail.free, fail.free_blocks, fail.largest, info.message()));
        pstore(&text.buf[..text.n]);
    }
    let (line, col, file) = match info.location() {
        Some(l) => (l.line(), l.column(), l.file()),
        None => (0, 0, ""),
    };
    let fb = file.as_bytes();
    let tail = &fb[fb.len().saturating_sub(8)..];
    let mut t = [0u8; 16];
    t[..tail.len()].copy_from_slice(tail);
    t[8..].copy_from_slice(&head.buf[..8]);
    unsafe {
        let w = |off: usize, v: u64| write_volatile((RAMOOPS_RESULT + off) as *mut u64, v);
        w(0x00, RESULT_MAGIC);
        w(0x08, num);
        w(0x10, heap);
        w(0x18, 0xEE00 | (LAST_CRUMB.load(core::sync::atomic::Ordering::Relaxed) & 0xFF));
        w(0x20, (line as u64) | (((col as u64) & 0xFF) << 32));
        w(0x28, crate::exception_count());
        if fail.size != 0 {
            w(0x30, fail.size as u64 | core << 56);
            w(0x38, fail.caller as u64);
            w(0x40, fail.largest as u64 | (fail.align.trailing_zeros() as u64) << 56);
        }
        core::ptr::copy_nonoverlapping(t.as_ptr(), (RAMOOPS_RESULT + 0xA0) as *mut u8, 16);
        ferros_hal::mmio::cache_clean(RAMOOPS_RESULT, 0x180);
        core::arch::asm!("dsb sy");
    }
    // The whole panic for the next boot's flash log: its own record, sealed by a hash (`PANIC_RECORD`).
    let mut msg = Buf::<{ ferros_ledger::death::MESSAGE_MAX }>::new();
    let _ = core::fmt::write(&mut msg, format_args!("{}", info.message()));
    // WHY the cut: the file's path is the compiler's, any length; the record's field holds 2^8 bytes.
    let fb = &fb[..fb.len().min(ferros_ledger::death::FILE_MAX)];
    let words = [crate::flashlog::boot(), core, LAST_CRUMB.load(core::sync::atomic::Ordering::Relaxed), line as u64, col as u64, msg.n as u64, fb.len() as u64, if fail.size != 0 { fail.size as u64 | core << 56 } else { 0 }, fail.caller as u64, fail.largest as u64 | (fail.align.trailing_zeros() as u64) << 56, cntpct()];
    let mut r = [0u8; RECORD_HASH];
    for (k, w) in words.iter().enumerate() {
        r[8 + 8 * k..16 + 8 * k].copy_from_slice(&w.to_le_bytes());
    }
    r[..8].copy_from_slice(&PANIC_MAGIC.to_le_bytes());
    r[RECORD_FILE..RECORD_FILE + fb.len()].copy_from_slice(fb);
    r[RECORD_MESSAGE..RECORD_MESSAGE + msg.n].copy_from_slice(&msg.buf[..msg.n]);
    let h = blake3::hash(&r);
    unsafe {
        core::ptr::copy_nonoverlapping(r.as_ptr(), PANIC_RECORD as *mut u8, RECORD_HASH);
        core::ptr::copy_nonoverlapping(h.as_bytes().as_ptr(), (PANIC_RECORD + RECORD_HASH) as *mut u8, 32);
        ferros_hal::mmio::cache_clean(PANIC_RECORD, RECORD_HASH + 32);
        core::arch::asm!("dsb sy");
    }
}

/// The kernel's panic, whole, for the next boot (owner, 2026-11-18: "is there a way to actually log that so someone doesn't have to put eyes on it and then it vanishes?"): a record of its own in the ramoops page after the report block, which a warm reset keeps.
/// The report block's words (G#08 to G#A8) are shared with the vault's boot report and the fault sink, so a reboot after a clean run read them as a panic and the next boot's flash log said "previous boot ended" over garbage every time; and they held 16 bytes of the text.
/// Layout (RAM only, never stored: the next boot turns it into a `kernel.panic` ledger entry with typed fields): the magic, then u64 words (the boot, the core, the last crumb, the line, the column, the message's and the file's lengths, the heap's last refusal in three words as r[6..8], the counter), the file at G#80 (2^8 bytes), the message at G#180 (2^9 bytes), and BLAKE3 over all of that at G#380.
/// A record is believed only when the magic and the hash both hold: DRAM after a power loss, or Android's pmsg ring after a jump, is never logged as a panic.
pub const PANIC_RECORD: usize = RAMOOPS_RESULT + 0x1000;
/// "FePanic0", little-endian.
const PANIC_MAGIC: u64 = u64::from_le_bytes(*b"FePanic0");
const RECORD_FILE: usize = 0x80;
const RECORD_MESSAGE: usize = RECORD_FILE + ferros_ledger::death::FILE_MAX;
const RECORD_HASH: usize = RECORD_MESSAGE + ferros_ledger::death::MESSAGE_MAX;

/// The fault sink's record (main.rs `.Lexc_recover`, a synchronous exception at EL2 before the vault's report took the block): "FeFault0", then ELR, FAR and ESR, written by the sink's assembly beside the block's shared words.
/// The magic alone says it was written this way (a 64-bit word decayed DRAM does not make by chance); the hash a panic record carries is not worth the assembly.
pub const FAULT_RECORD: usize = RAMOOPS_RESULT + 0x1400;
const FAULT_MAGIC: u64 = u64::from_le_bytes(*b"FeFault0");

/// What the last boot's end left, read once at this boot's `arm_safety` and cleared there.
pub struct PreviousEnd {
    pub boot: u64,
    pub core: u64,
    pub crumb: u64,
    pub line: u64,
    pub column: u64,
    pub file: alloc::string::String,
    pub message: alloc::string::String,
    /// The heap's last refusal (size | core << 56, caller, largest | log2 align << 56), 0 when none.
    pub heap: [u64; 3],
}

static mut PREV_PANIC: [u8; RECORD_HASH] = [0; RECORD_HASH];
static PREV_PANIC_OK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static mut PREV_FAULT: [u64; 3] = [0; 3];
static PREV_FAULT_OK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The last boot's panic, if a record whose magic and hash hold was left (`PANIC_RECORD`).
pub fn previous_panic() -> Option<PreviousEnd> {
    if !PREV_PANIC_OK.load(core::sync::atomic::Ordering::Acquire) {
        return None;
    }
    let r = unsafe { &*(&raw const PREV_PANIC) };
    let w = |k: usize| u64::from_le_bytes(r[8 + 8 * k..16 + 8 * k].try_into().unwrap());
    // The lengths were written by `record_panic` within their fields, and the hash says these bytes are what it wrote.
    let (m, f) = (w(5) as usize, w(6) as usize);
    let text = |b: &[u8]| alloc::string::String::from_utf8_lossy(b).into_owned();
    Some(PreviousEnd { boot: w(0), core: w(1), crumb: w(2), line: w(3), column: w(4), file: text(&r[RECORD_FILE..RECORD_FILE + f]), message: text(&r[RECORD_MESSAGE..RECORD_MESSAGE + m]), heap: [w(7), w(8), w(9)] })
}

/// The last boot's early fault (ELR, FAR, ESR), if the sink left its record.
pub fn previous_fault() -> Option<[u64; 3]> {
    PREV_FAULT_OK.load(core::sync::atomic::Ordering::Acquire).then(|| unsafe { *(&raw const PREV_FAULT) })
}

/// At `arm_safety`: the two records read, believed only whole (the panic's magic and hash, the fault's magic), and cleared, so each is logged once.
fn previous_records() {
    unsafe {
        let mut r = [0u8; RECORD_HASH];
        core::ptr::copy_nonoverlapping(PANIC_RECORD as *const u8, r.as_mut_ptr(), RECORD_HASH);
        let mut h = [0u8; 32];
        core::ptr::copy_nonoverlapping((PANIC_RECORD + RECORD_HASH) as *const u8, h.as_mut_ptr(), 32);
        // WHY the length checks beside the hash: the hash is not keyed, and this DRAM is not the kernel's alone (Android's pmsg ring after a jump, the hv); a record with a good hash and a length past its field would slice past the record and panic this boot, every boot.
        let lens = u64::from_le_bytes(r[48..56].try_into().unwrap()) as usize <= ferros_ledger::death::MESSAGE_MAX && u64::from_le_bytes(r[56..64].try_into().unwrap()) as usize <= ferros_ledger::death::FILE_MAX;
        if u64::from_le_bytes(r[..8].try_into().unwrap()) == PANIC_MAGIC && *blake3::hash(&r).as_bytes() == h && lens {
            *(&raw mut PREV_PANIC) = r;
            PREV_PANIC_OK.store(true, core::sync::atomic::Ordering::Release);
        }
        let f = |k: usize| read_volatile((FAULT_RECORD + 8 * k) as *const u64);
        if f(0) == FAULT_MAGIC {
            *(&raw mut PREV_FAULT) = [f(1), f(2), f(3)];
            PREV_FAULT_OK.store(true, core::sync::atomic::Ordering::Release);
        }
        write_volatile(PANIC_RECORD as *mut u64, 0);
        write_volatile(FAULT_RECORD as *mut u64, 0);
        ferros_hal::mmio::cache_clean(PANIC_RECORD, 8);
        ferros_hal::mmio::cache_clean(FAULT_RECORD, 8);
        core::arch::asm!("dsb sy");
    }
}

/// Text into a fixed buffer, the rest dropped: the panic report formats without the heap, which may be what failed.
struct Buf<const N: usize> {
    buf: [u8; N],
    n: usize,
}
impl<const N: usize> Buf<N> {
    fn new() -> Self {
        Buf { buf: [0u8; N], n: 0 }
    }
}
impl<const N: usize> core::fmt::Write for Buf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.n < N {
                self.buf[self.n] = b;
                self.n += 1;
            }
        }
        Ok(())
    }
}

/// The heap in one word for the report block (r[2]): bits 0-31 the free bytes in KiB, 32-47 the free blocks, 48-63 the largest free block in 64 KiB units. Until 2026-11-12 it was the free bytes in 24 bits (22 MiB free read as 6) and the free blocks in 8.
fn heap_word(free: usize, blocks: usize, largest: usize) -> u64 {
    // WHY the masks: each field is cut to its own bits so none spills into the next (only past 4 TiB free, 65535 free blocks or 4 GiB in one block would a field wrap, and then only itself).
    ((free as u64 >> 10) & 0xFFFF_FFFF) | ((blocks as u64 & 0xFFFF) << 32) | ((largest as u64 >> 16) << 48)
}

/// Cluster watchdogs (s3c2410 block: WTCON +0, WTDAT +4, WTCNT +8; RSTEN b0, EN b5, DIV128 3<<3, PRESCALE 0xFF<<8). Armed at WDT_COUNT (1 s; the longest window, ~87 s, until 2026-11-05); a pure spin with no pets resets warm instead of hanging forever.
const WATCHDOGS: [usize; 2] = [0x1006_0000, 0x1007_0000];
/// The watchdog window (owner, 2026-11-05: "1s?"): 750 ticks of prescaler 256 and divider 128 from the 24.576 MHz oscillator, 1.333 ms a tick, is 1 s; written at the arm and reloaded by every pet. Measured before choosing it: the longest stretch without a pet is 213 ms on a cold boot, 80 ms across a reload's hand-over, 316 ms in a reloaded kernel's start (DIAG WDT_GAP_MAX_US, WDT_HANDOVER_US); the hv's re-arm at the jump keeps the longest window until the jump's stretch is measured. `diag wdt rate` checks the tick against the counter.
pub const WDT_COUNT: u32 = 750;

/// Make a hang self-reporting and self-recovering (no button reset, which cold-resets and wipes pmsg).
/// 1. Fault sink: the sync exception handler records the first fault (ELR/FAR/ESR/count) into the result block and warm-resets, so the next Linux boot prints it. The pmsg zone can come up filled with FF (seen on hardware), which would defeat the sink's "already recorded" guard on 0xA0 and pollute every unwritten slot, so the report slots are zeroed first.
/// 2. Cluster watchdogs armed.
/// 3. The last boot's end, if it ended in a kernel panic or an early fault: its own records (`PANIC_RECORD`, `FAULT_RECORD`), believed only whole, kept for the service to write to the flash log once that is up (`previous_panic`, `previous_fault`), since they are cleared here and a reboot is otherwise silent.
/// Until 2026-11-18 the block's shared words were logged instead whenever any was not zero, and the vault's own boot report fills them every boot: every boot after a clean one logged "previous boot ended" over the vault's words.
pub fn arm_safety() {
    previous_records();
    unsafe {
        for off in [0x08usize, 0x10, 0x20, 0x28, 0xA0, 0xA8, 0x30, 0x38, 0x40] {
            write_volatile((RAMOOPS_RESULT + off) as *mut u64, 0);
        }
        ferros_hal::mmio::cache_clean(RAMOOPS_RESULT, 0x180);
        write_volatile(&raw mut crate::__exc_sink, RAMOOPS_RESULT as u64);
    }
    const WDT_ARM: u32 = 0xFF00 | (3 << 3) | (1 << 5) | (1 << 0);
    // The arm is the first pet the window measures from; a hand-over stamp left by the hv's jump or a reload says how long the stretch before it ran unpetted.
    let now = cntpct();
    unsafe {
        let kind = read_volatile((HANDOVER_STAMP + 8) as *const u64);
        if kind == b'J' as u64 || kind == b'R' as u64 || kind == b'X' as u64 || kind == b'S' as u64 {
            let stamp = read_volatile(HANDOVER_STAMP as *const u64);
            HANDOVER_GAP_US.store(now.wrapping_sub(stamp) * 1_000_000 / cntfrq(), core::sync::atomic::Ordering::Relaxed);
            HANDOVER_KIND.store(kind, core::sync::atomic::Ordering::Relaxed);
            write_volatile((HANDOVER_STAMP + 8) as *mut u64, 0);
            core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) HANDOVER_STAMP as u64);
        }
    }
    LAST_PET.store(now, core::sync::atomic::Ordering::Relaxed);
    for &wdt in &WATCHDOGS {
        unsafe {
            write_volatile((wdt + 0x04) as *mut u32, WDT_COUNT);
            write_volatile((wdt + 0x08) as *mut u32, WDT_COUNT);
            write_volatile(wdt as *mut u32, WDT_ARM);
        }
    }
}

/// Reload both cluster watchdog counters. Loops that legitimately run long (the USB service loop) call this every iteration; a real hang stops the pets and the watchdog resets warm.
/// Set once a watchdog reset has been ordered (`reboot_to_bootloader`): from then on nothing pets the watchdogs. The vault pets them on every operation (kvault.rs), and the map writes the vault from the worker cores all the time, so the reset that `bridge reboot fastboot` waits for never came (2026-10-24: 64 s of a frozen service loop, USB gone, ferros still running after).
static RESET_ORDERED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Stop every pet from here on, as an ordered reset does, but with no reboot mode stamped and the watchdogs left as they run: the next expiry resets warm and ABL boots the active slot again (board.rs `probe_starve`: an akita bring-up build that must not hang where no host can see it).
pub fn starve_watchdogs() {
    RESET_ORDERED.store(true, core::sync::atomic::Ordering::Relaxed);
}

/// The watchdog window's measurement (owner, 2026-11-05: "TIME IT!"): the counter at the last pet from any core, the longest gap between two pets and the counter when it ended, and how many pets; DIAG reports them, so the window can be set from the longest stretch the kernel really goes without petting.
static LAST_PET: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static PET_GAP_MAX: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static PET_GAP_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static PETS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Where a hand-over leaves its last pet for the next kernel, which no running code can pet through: the hv's re-arm at the jump ('J'), a reload's hand-off to the copy stub ('R'), the kernel's restart from a kept kernel ('X', restart.rs) and its restart thru the seed ('S', `handover_stamp_seed`: the seed's whole run is inside that one). The counter at G#2C0, the kind at G#2C8; the next kernel's arm_safety turns them into WDT_HANDOVER_US and clears the kind.
pub const HANDOVER_STAMP: usize = RAMOOPS_RESULT + 0x2C0;
/// The last hand-over's gap in microseconds and its kind (0 none), from arm_safety.
pub static HANDOVER_GAP_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static HANDOVER_KIND: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The last pet before a hand-over, stamped for the next kernel to measure from.
pub fn handover_stamp(kind: u8) {
    pet_watchdogs();
    unsafe {
        write_volatile(HANDOVER_STAMP as *mut u64, cntpct());
        write_volatile((HANDOVER_STAMP + 8) as *mut u64, kind as u64);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) HANDOVER_STAMP as u64);
    }
}

/// The watchdogs' count across a restart thru the seed (restart.rs; docs/ONE-VAULT.md decision 9): 2^12 ticks of 1.333 ms, 5.46 s, written once into both counters as the last pet before the copy stub.
/// The watchdogs stay armed as they run (WTCON is not written): a seed that hangs, or halts, is reset when this count runs out, and the kernel the seed starts puts `WDT_COUNT` back at its `arm_safety`.
/// WHY not `WDT_COUNT`: nothing feeds the watchdogs from this pet to the next kernel's `arm_safety`, and the seed alone runs for most of that second.
/// PROOF, the stretch in its parts, each measured on the Pro:
/// the hand-over to the stub and the stub's copy, under 80 ms (a reload's whole hand-over, which copies a kernel where this copies the seed's 128 KiB);
/// the seed from its entry to its jump, 0.88 s (docs/SEED.md, 2026-12-10; 0.85 s on 2026-12-11), of which 0.82 s is a kernel of 6.9 MB read and verified;
/// the flash's rail cut, 1/64 s, which the seed adds on this path alone (it finds the rail on);
/// the kernel from its entry to `arm_safety`, under 323 ms (the hv's whole jump to that point, which holds more).
/// 0.08 + 0.88 + 0.016 + 0.323 is 1.30 s, past `WDT_COUNT`'s 1 s. Where the seed reads the active kernel, refuses it and reads the one before, 0.82 s more: 2.12 s.
/// 5.46 s is 2.5 times that worst case, and 4.2 times the plain one.
/// What it does not cover: the seed's read grows with the kernel's size, so two kernels of about 18 MB each no longer fit; the count is then raised (the counter holds 2^16 - 1 ticks, 87 s), or the seed feeds the watchdogs itself.
pub const SEED_WDT_COUNT: u32 = 1 << 12;

/// The last pet before a restart thru the seed: the stamp as every hand-over leaves it (kind 'S'), then the long count in both counters.
/// The counters are written directly, whatever holds the ordinary pets off: nothing else may pet after this (the workers are off, and this core goes to the stub).
pub fn handover_stamp_seed() {
    handover_stamp(b'S');
    for &wdt in &WATCHDOGS {
        // SAFETY: the cluster watchdogs' counter registers (WTCNT, +8), which every pet writes.
        unsafe { write_volatile((wdt + 0x08) as *mut u32, SEED_WDT_COUNT) };
    }
}

/// The seed's block in the report page (seed/src/board.rs `REPORT_BLOCK`): sixteen words, A#12 stage times, the SError word, the two crash words, the stage word.
pub const SEED_REPORT: usize = RAMOOPS_RESULT + 0x800;
/// The seed's stage word when its last store was the one before its jump to a kernel (seed/src/map.rs `off_and_jump`).
const SEED_JUMPED: u64 = 0x5EED_0006;
/// The seed's sixteen words as this kernel found them at its entry, and the counter then.
static SEED_WORDS: [core::sync::atomic::AtomicU64; 16] = [const { core::sync::atomic::AtomicU64::new(0) }; 16];
static SEED_READ_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Whether this kernel was entered by a reload into RAM (an odd `x0`, service.rs RELOAD's Exec).
static RAM_RELOADED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The seed's block read once, at entry with the MMU off (`detect_jump`), so the words are DRAM's and no line of the page is in this kernel's cache: the seed stores there uncached at the next restart, and nothing here writes the block.
fn seed_report_read() {
    for (k, w) in SEED_WORDS.iter().enumerate() {
        // SAFETY: sixteen aligned words of the report page, DRAM that every boot path leaves readable.
        w.store(unsafe { read_volatile((SEED_REPORT + 8 * k) as *const u64) }, core::sync::atomic::Ordering::Relaxed);
    }
    SEED_READ_AT.store(cntpct(), core::sync::atomic::Ordering::Relaxed);
}

/// Whether the seed started a kernel as the last thing it did before this kernel read its block: the stage word is the jump's, whole.
/// The hv's gate sets a bit in the word as it starts the packed image (ferros_hv gate.rs `SEED_BEFORE`, hvs since 2026-12-11) and the seed's first instruction overwrites the word, so under such an hv a whole word means the seed ran after the gate, or after a restart's jump, and the image the hv keeps for a restart, the one its gate starts, is that seed.
/// A kernel reloaded into RAM reads the word its session's seed left, which still says what the hv keeps.
pub fn seed_started() -> bool {
    SEED_WORDS[15].load(core::sync::atomic::Ordering::Relaxed) == SEED_JUMPED
}

/// Whether the seed's jump is what entered this very kernel, so the hardware it finds is as the seed left it: the UFS link above all (cold_ufs.rs `bring_up` adopts it on this word alone).
/// Narrower than `seed_started`, whose word stays in DRAM for the whole session: a kernel reloaded into RAM and a kernel restarted from the kernel's own kept copy both still read G#5EED_0006, and what they find is what the kernel before them left (its link may be in hibernate, a state the seed never leaves).
/// Every other way in that reads the word whole passed the seed last: cold from the bootloader, thru a gate, by a restart's jump to the hv's kept seed, or by the hv's jump from Android.
pub fn seed_handed_over() -> bool {
    #[cfg(all(feature = "pixel8", not(shim_handoff)))]
    if crate::restart::warm().is_some() {
        return false;
    }
    seed_started() && !RAM_RELOADED.load(core::sync::atomic::Ordering::Relaxed)
}

/// The seed's timeline as this boot found it, one line for the flash log and `diag boot`: the stage word, and where the seed started this kernel every stage's time since its first with the time from its last timed stage to this kernel's read.
pub fn seed_line() -> alloc::string::String {
    use core::sync::atomic::Ordering::Relaxed;
    let word = SEED_WORDS[15].load(Relaxed);
    if word != SEED_JUMPED {
        let why = match word {
            0 => "no seed has written it since the page was last cleared",
            w if w & (1 << 33) != 0 => "left by a run before this boot's gate, which started this kernel itself",
            w if w & (1 << 32) != 0 => "a halt the gate has acted on",
            _ => "not the word the seed leaves at its jump",
        };
        return alloc::format!("seed: no seed started this kernel: its stage word reads G#{word:X} ({why})");
    }
    let f = cntfrq();
    let t = |k: usize| SEED_WORDS[k].load(Relaxed) & 0x00FF_FFFF_FFFF_FFFF;
    let mut s = alloc::format!("seed: the seed started this kernel (stage word G#{word:X}); its stages, in ms from its first (stage G#{:X}, A#{} ms after the counter's start):", SEED_WORDS[0].load(Relaxed) >> 56, t(0) * 1000 / f);
    // The A#12 time words a boot that starts a kernel fills (seed/src/log.rs `stage`).
    for k in 1..12 {
        s.push_str(&alloc::format!(" G#{:X} +A#{}", SEED_WORDS[k].load(Relaxed) >> 56, t(k).wrapping_sub(t(0)) * 1000 / f));
    }
    let flash = if (1..12).any(|k| SEED_WORDS[k].load(Relaxed) >> 56 == 0x27) { "the flash found powered and cut first (stage G#27)" } else { "the flash found off (stage G#23)" };
    let serror = SEED_WORDS[12].load(Relaxed);
    s.push_str(&alloc::format!("; {flash}; A#{} ms from its last timed stage to this kernel's read of the page", SEED_READ_AT.load(Relaxed).wrapping_sub(t(11)) * 1000 / f));
    if serror != 0 {
        s.push_str(&alloc::format!("; the seed's SError word G#{serror:X}"));
    }
    s
}

/// Which way this kernel was entered, in words, for the same line: by the gate's mark as `ready::answered_by_hv` took it, the hand-over stamp `arm_safety` took, the kernel's own record, and the seed's word.
/// A production hv's gate answers 7 as a restart does (ferros_hv gate.rs `ask`), so 7 counts as a restart only with a restart's stamp beside it.
pub fn entered() -> &'static str {
    use core::sync::atomic::Ordering::Relaxed;
    let gate = crate::ready::GATE_TELEMETRY.load(Relaxed) & 0xFF;
    let kind = HANDOVER_KIND.load(Relaxed);
    let seed = seed_started();
    #[cfg(all(feature = "pixel8", not(shim_handoff)))]
    if crate::restart::warm().is_some() {
        return "entered by ferros's own restart from the kernel's kept copy, no bootloader and no seed";
    }
    if RAM_RELOADED.load(Relaxed) {
        return "entered by a reload into RAM from the kernel before: no bootloader, no seed, nothing checked";
    }
    match (gate, seed) {
        (6, true) => "entered by the hv's jump from Android, thru the seed",
        (6, false) => "entered by the hv's jump from Android",
        (7, true) if kind == b'S' as u64 => "entered by a restart thru the seed: the kernel before jumped to the hv's kept seed, no bootloader",
        (7, false) if kind == b'X' as u64 => "entered by a restart from the hv's kept image, a kernel: no bootloader, no seed",
        (7, true) => "entered thru an hv's gate that answers 7 (a production hv's, or a restart whose stamp was not found) and the seed",
        (7, false) => "entered thru an hv's gate that answers 7 (a production hv's, or a restart whose stamp was not found), no seed",
        (0, true) => "entered cold: the bootloader, then the seed, no hv",
        (0, false) => "entered cold: the bootloader, no hv and no seed",
        (_, true) => "entered cold: the bootloader, the hv's gate, then the seed",
        (_, false) => "entered cold: the bootloader, then the hv's gate, which packs a kernel: no seed",
    }
}

/// Pets held off for `diag wdt rate`'s measurement (a development tool): the counter must run untouched for it.
pub static PET_HOLD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// The watchdog's tick measured (`diag wdt rate`, development builds): every pet held off for 200 ms, the first watchdog's counter read before and after; returns (ticks counted, microseconds), so the window in seconds is WDT_COUNT · us / ticks / 10^6. 200 ms is 150 ticks at the assumed 1.333 ms, well inside the 1 s window.
pub fn wdt_rate() -> (u32, u64) {
    use core::sync::atomic::Ordering::Relaxed;
    pet_watchdogs();
    PET_HOLD.store(true, Relaxed);
    let (t0, c0) = (cntpct(), unsafe { read_volatile((WATCHDOGS[0] + 0x08) as *const u32) });
    while cntpct().wrapping_sub(t0) < cntfrq() / 5 {
        core::hint::spin_loop();
    }
    let (t1, c1) = (cntpct(), unsafe { read_volatile((WATCHDOGS[0] + 0x08) as *const u32) });
    PET_HOLD.store(false, Relaxed);
    pet_watchdogs();
    (c0.wrapping_sub(c1), t1.wrapping_sub(t0) * 1_000_000 / cntfrq())
}

/// The panic screen's pet (glass.rs `hold`): both watchdogs reloaded whatever stops every other pet (the panic stopped them all), and the last pet stamped, so a worker's stall catcher does not take the held screen for a stall.
pub fn pet_for_panic() {
    LAST_PET.store(cntpct(), core::sync::atomic::Ordering::Relaxed);
    for &wdt in &WATCHDOGS {
        // SAFETY: the cluster watchdogs' counter registers (WTCNT, +8), which every pet writes.
        unsafe { write_volatile((wdt + 0x08) as *mut u32, WDT_COUNT) };
    }
}

pub fn pet_watchdogs() {
    if RESET_ORDERED.load(core::sync::atomic::Ordering::Relaxed) || PET_HOLD.load(core::sync::atomic::Ordering::Relaxed) || crate::board::probe_spent() {
        return;
    }
    use core::sync::atomic::Ordering::Relaxed;
    let now = cntpct();
    let prev = LAST_PET.swap(now, Relaxed);
    // Before the arm stamps it (the shim's paths) there is no gap to measure.
    if prev != 0 {
        let gap = now.wrapping_sub(prev);
        if gap > PET_GAP_MAX.fetch_max(gap, Relaxed) {
            PET_GAP_AT.store(now, Relaxed);
        }
    }
    PETS.fetch_add(1, Relaxed);
    for &wdt in &WATCHDOGS {
        unsafe { write_volatile((wdt + 0x08) as *mut u32, WDT_COUNT) };
    }
}

/// The stall catcher's record (the Pro's watchdog reset of 2026-11-08: the X3 held the kernel lock past the watchdog's second in the middle of a cutout scan, and nothing said where). When the watchdog has gone half its window unpetted, a worker asks the core that holds the kernel lock (with the lock free, the kernel's own core) where it is (SGI 2, main.rs `.Lirq_dump`) and keeps the answer here, cleaned to DRAM, so the reset that follows leaves the stalled core's place for the next boot. Six words at +G#260: the head (bits 0-7 the stalled core + 1, 8-15 the core that caught it, 16-39 milliseconds since the last pet, 40-47 the kernel lock's holder + 1 or 0, 48-63 stalls caught this boot), ELR (0: the core did not take the SGI within a millisecond, its interrupts masked), x30, SPSR, the kernel lock's note at the catch (slot 0: holder and call site), the counter at the catch. The previous boot's six at +G#290 (`notes_rotate`); DIAG STALL_* and PREV_STALL_*, and the decoded lines `diag` prints. Addresses decode against the kernel ELF (`aarch64-linux-gnu-addr2line -e target/aarch64-unknown-none/release/ferros_kernel`).
pub const STALL: usize = RAMOOPS_RESULT + 0x260;
pub const STALL_WORDS: usize = 6;
/// The last pet the caught stall followed: one catch per stall, however many cores look.
static STALL_FOR: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static STALLS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// From the workers (their idle loop, and their spin on a held kernel lock): catch a stall of the kernel's core or of the lock's holder while the watchdog still runs. Costs two loads and a compare when nothing is stalled.
pub fn stall_check() {
    use core::sync::atomic::Ordering::{AcqRel, Relaxed};
    let last = LAST_PET.load(Relaxed);
    if last == 0 || RESET_ORDERED.load(Relaxed) || PET_HOLD.load(Relaxed) {
        return;
    }
    let (f, now) = (cntfrq(), cntpct());
    if now.wrapping_sub(last) < f >> 1 || STALL_FOR.swap(last, AcqRel) == last {
        return;
    }
    let holder = crate::process::holder();
    let me = crate::process::core();
    let target = if holder != 0 { holder - 1 } else { crate::process::kernel_mask().trailing_zeros() as usize };
    // A core never spins on a lock it holds, and the idle loop holds none: only the kernel's own core finding itself silent (no lock held) lands here, with nobody else to ask.
    if target == me {
        return;
    }
    let d = unsafe {
        core::ptr::write_volatile(&raw mut crate::__core_dump[target], [0; 16]);
        // SGI 2 (ICC_SGI1R_EL1: INTID bits 24-27, Aff1 bits 16-23, target list bit 0 = Aff0 0), as `diag core` sends it.
        core::arch::asm!("dsb sy", "msr S3_0_C12_C11_5, {v}", "isb", v = in(reg) ((target as u64) << 16) | (2u64 << 24) | 1);
        let t = cntpct();
        while core::ptr::read_volatile(&raw const crate::__core_dump[target][0]) == 0 && cntpct().wrapping_sub(t) < f >> 10 {
            core::hint::spin_loop();
        }
        core::ptr::read_volatile(&raw const crate::__core_dump[target])
    };
    let n = STALLS.fetch_add(1, Relaxed) + 1;
    let ms = now.wrapping_sub(last) * 1000 / f;
    let head = (target as u64 + 1) | (me as u64) << 8 | ms << 16 | (holder as u64) << 40 | n << 48;
    // Not answered (its interrupts masked): the UFS lock's holder and site in the ELR's place, the storage locks the stalled core holds in the LR's.
    let (ufs, ranks) = crate::process::stall_extra(target);
    // And in the counter's place the hold's own account (devsched `WHAT`: bit 63 a syscall, its number, x1's low byte, the thread).
    let words = if d[0] == 0 { [head, 0, ufs, ranks, note_read(0), crate::devsched::WHAT.load(Relaxed)] } else { [head, d[0], d[9], d[1], note_read(0), now] };
    // komodo bring-up: the catch into the RAM log as well, with the stalled core's last crumbs: its next boot is Android, which shows that log and not the record below.
    if crate::board::komodo() {
        use core::fmt::Write;
        let mut s = crate::board::Line([0; 1 << 10], 0);
        let _ = write!(s, "ferros: komodo stall A#{n}: core A#{target} silent A#{ms} ms, caught by core A#{me}, lock holder+1 A#{holder}, answered {}, words G#{:X} G#{:X} G#{:X}; its crumbs, newest first (G#crumb@ms before):", d[0] != 0, words[1], words[2], words[3]);
        let p = &CORE_CRUMBS[target];
        let k0 = p[2 * CORE_CRUMB_N].load(Relaxed) as usize;
        for back in 1..=CORE_CRUMB_N {
            let k = k0.wrapping_sub(back) & (CORE_CRUMB_N - 1);
            let _ = write!(s, " {:X}@{}", p[2 * k].load(Relaxed), now.wrapping_sub(p[2 * k + 1].load(Relaxed)) * 1000 / f);
        }
        let _ = s.write_str("\n");
        pstore(&s.0[..s.1]);
    }
    unsafe {
        for (i, &w) in words.iter().enumerate() {
            write_volatile((STALL + i * 8) as *mut u64, w);
        }
        core::arch::asm!("dc civac, {a}", "dc civac, {b}", "dsb sy", a = in(reg) STALL as u64, b = in(reg) (STALL + (STALL_WORDS - 1) * 8) as u64);
    }
}

/// How many stalls the catcher has caught this boot (the service loop writes each new one to the flash log, so it survives a power-off, where the record in DRAM does not).
pub fn stalls() -> u64 {
    STALLS.load(core::sync::atomic::Ordering::Relaxed)
}

/// The stall record: this boot's (`prev` false) or the previous boot's.
pub fn stall_read(prev: bool) -> [u64; STALL_WORDS] {
    let base = if prev { STALL + STALL_WORDS * 8 } else { STALL };
    core::array::from_fn(|i| unsafe { read_volatile((base + i * 8) as *const u64) })
}

/// Breadcrumb at G#18 (kernel prints it as `mbr_sig`): bumped per step so a stall leaves the last marker; the completed report writes low byte 0 (or an exit reason).
/// Where the post-mortem notes live: the ramoops result page, beside the crumb (+G#18) that has survived every kind of reset — slots 0-7 at +G#100, the previous boot's at +G#140. Every other home tried got overwritten by something at boot (2026-10-23: the gate, a log, the 17 MB gate image, the modem firmware, and G#B000_0000 read back as noise).
pub const NOTES: usize = RAMOOPS_RESULT + 0x100;
/// Slot 0: the kernel lock's holder and where it took the lock (process.rs `lock`): bits 0-7 the core + 1 (0 = free), 8-31 the call site's line, 32-63 the first four bytes of its file's name (`serv` for service.rs, `proc` for process.rs). Slots 1-5: cores 4-8's last crumb, the core in the top byte. Slot 6: the clock policy's state (top byte: 1 rest, 2 active, 3 dark) and CNTHCTL_EL2 at the last switch (service.rs `clock_profile`; G#F7 is the event stream at bit 15 with the counters open). Slot 7: the switch count (bits 40-63) and the counter at the last switch, shifted right 16.
pub fn note(slot: usize, v: u64) {
    unsafe {
        let a = NOTES + (slot & 7) * 8;
        write_volatile(a as *mut u64, v);
        core::arch::asm!("dc civac, {a}", a = in(reg) a as u64);
    }
}
/// ferros's console, mirrored into Android's pstore console ring (ramoops at G#FD3F_F000, 2 MiB: u32 "DBGC", u32 start, u32 size, then the ring), the RAM log the hv writes and that survives a warm reset. A session that dies before anyone reads `diag console` (the jumps from Android that ended in a watchdog reset before USB, 2026-11-01) leaves its whole log there for the next boot (`tools/husky-pstore.sh`). Same layout and wrap as the hv's `pstore::log`; nothing written while the ring has no signature.
const PSTORE_ZONE: usize = 0xFD3F_F000;
const PSTORE_BUF: u32 = 0x20_0000 - 12;
pub fn pstore(bytes: &[u8]) {
    unsafe {
        if read_volatile(PSTORE_ZONE as *const u32) != 0x4347_4244 {
            // komodo: its bootloader hands the zone over with no header on most starts from fastboot ("unable to get a real pram. create a dummy pram buffer" in its log; of five sessions on 2026-12-15 one left lines), so there the kernel starts an empty ring of its own.
            if !crate::board::komodo() {
                return;
            }
            write_volatile(PSTORE_ZONE as *mut u32, 0x4347_4244);
            write_volatile((PSTORE_ZONE + 4) as *mut u32, 0);
            write_volatile((PSTORE_ZONE + 8) as *mut u32, 0);
        }
        let mut start = read_volatile((PSTORE_ZONE + 4) as *const u32);
        let mut size = read_volatile((PSTORE_ZONE + 8) as *const u32);
        // The header is written by others (the bootloader, Linux, the hv): a start or size past the ring would put these writes outside the 2 MiB zone, over whatever lies beyond it. Such a header is not ours to repair: nothing is written.
        if start >= PSTORE_BUF || size > PSTORE_BUF {
            return;
        }
        let first = start;
        for &b in bytes {
            write_volatile((PSTORE_ZONE + 12 + start as usize) as *mut u8, b);
            start = if start + 1 >= PSTORE_BUF { 0 } else { start + 1 };
            if size < PSTORE_BUF {
                size += 1;
            }
        }
        write_volatile((PSTORE_ZONE + 4) as *mut u32, start);
        write_volatile((PSTORE_ZONE + 8) as *mut u32, size);
        // To DRAM now: the ring is cacheable under ferros's map, and a session that dies by watchdog takes its dirty lines with it (the jumps of 2026-11-02 lost their last lines, and the 60 s escape's thread dump, while the crumbs, cleaned, survived). The written span (wrapped: both parts) and the header.
        let clean = |a: usize, n: usize| {
            let mut p = a & !63;
            while p < a + n {
                core::arch::asm!("dc civac, {p}", p = in(reg) p as u64);
                p += 64;
            }
        };
        if first as usize + bytes.len() <= PSTORE_BUF as usize {
            clean(PSTORE_ZONE + 12 + first as usize, bytes.len());
        } else {
            clean(PSTORE_ZONE + 12 + first as usize, PSTORE_BUF as usize - first as usize);
            clean(PSTORE_ZONE + 12, bytes.len() - (PSTORE_BUF as usize - first as usize));
        }
        clean(PSTORE_ZONE, 12);
        core::arch::asm!("dsb sy");
    }
}

/// Each core's last register access a process asked for (SYS_MMIO_READ/WRITE), at +G#180 + core*8: the physical address, bit 63 set for a write; the previous boot's at +G#1C8 (`bridge read FD6001C8 48`). A bus stall on a block whose clock or power is off leaves the core inside that access with the kernel lock held and the watchdog to reset it: this names the register (the jump from Android stalled on the display's modeset, 2026-11-01).
pub const MMIO_NOTES: usize = RAMOOPS_RESULT + 0x180;
pub fn note_mmio(v: u64) {
    let mpidr: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
    let a = MMIO_NOTES + (((mpidr >> 8) & 0xF) as usize % 9) * 8;
    unsafe {
        write_volatile(a as *mut u64, v);
        core::arch::asm!("dc civac, {a}", a = in(reg) a as u64);
    }
}
pub fn note_read(slot: usize) -> u64 {
    unsafe { read_volatile((NOTES + (slot & 15) * 8) as *const u64) }
}

/// At boot, before any note is written: the previous boot's notes copied to RESULT+G#980 (`bridge read 819FF980 64`), and the live slots cleared — so a boot that hung leaves its last per-core crumbs readable from the boot after it.
pub fn notes_rotate() {
    unsafe {
        for i in 0..8 {
            let v = read_volatile((NOTES + i * 8) as *const u64);
            write_volatile((NOTES + 0x40 + i * 8) as *mut u64, v);
            write_volatile((NOTES + i * 8) as *mut u64, 0);
            core::arch::asm!("dc civac, {a}", "dc civac, {b}", a = in(reg) (NOTES + i * 8) as u64, b = in(reg) (NOTES + 0x40 + i * 8) as u64);
        }
        for i in 0..9 {
            let v = read_volatile((MMIO_NOTES + i * 8) as *const u64);
            write_volatile((MMIO_NOTES + 0x48 + i * 8) as *mut u64, v);
            write_volatile((MMIO_NOTES + i * 8) as *mut u64, 0);
            core::arch::asm!("dc civac, {a}", "dc civac, {b}", a = in(reg) (MMIO_NOTES + i * 8) as u64, b = in(reg) (MMIO_NOTES + 0x48 + i * 8) as u64);
        }
        for i in 0..9 {
            let v = read_volatile((CORE_CRUMB_LAST + i * 8) as *const u64);
            write_volatile((CORE_CRUMB_LAST + 0x80 + i * 8) as *mut u64, v);
            write_volatile((CORE_CRUMB_LAST + i * 8) as *mut u64, 0);
            core::arch::asm!("dc civac, {a}", "dc civac, {b}", a = in(reg) (CORE_CRUMB_LAST + i * 8) as u64, b = in(reg) (CORE_CRUMB_LAST + 0x80 + i * 8) as u64);
        }
        for i in 0..STALL_WORDS {
            let v = read_volatile((STALL + i * 8) as *const u64);
            write_volatile((STALL + (STALL_WORDS + i) * 8) as *mut u64, v);
            write_volatile((STALL + i * 8) as *mut u64, 0);
            core::arch::asm!("dc civac, {a}", "dc civac, {b}", a = in(reg) (STALL + i * 8) as u64, b = in(reg) (STALL + (STALL_WORDS + i) * 8) as u64);
        }
        core::arch::asm!("dsb sy");
    }
}

/// Handoff hang localizer (behind FERROS_FP_SCAN): a monotonic step written to r[9] (RAMOOPS_RESULT + 0x48), a slot nothing else writes, cleaned so it survives the watchdog reset. The furthest step printed in the next Android boot's "ferros: r[08..11]" dump (the second word) is the last point the handoff reached; it hung in the step after it. A no-op unless FERROS_FP_SCAN is set, so normal builds are untouched.
pub fn mark(step: u64) {
    if option_env!("FERROS_FP_SCAN").is_none() {
        return;
    }
    unsafe {
        write_volatile((RAMOOPS_RESULT + 0x48) as *mut u64, step);
        ferros_hal::mmio::cache_clean(RAMOOPS_RESULT, 0x80);
    }
}

/// The kernel's core's stretches between crumbs (2026-11-18, slit-robust: a camera interrupt taken on the X3 while its render thread ran waited 876 us, and once 6 ms, for the service loop's pass to reach `run_slice` and wake the frame thread, no A715 being idle to notice), for `diag crumbs`: per crumb (its low byte) the longest stretch that ended at it, the crumb that began it, the counter at its end, and how many were 2^9 us or longer.
/// Only the X3 (MPIDR Aff1 8), whose crumbs are the service loop's; a stretch D1 to D2 holds `run_slice`'s slice of a thread at EL0 and is long by design.
pub static CRUMB_GAP: [[core::sync::atomic::AtomicU64; 4]; 256] = [const { [const { core::sync::atomic::AtomicU64::new(0) }; 4] }; 256];
static CRUMB_PREV: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static CRUMB_AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Per core (MPIDR Aff1): its last `CORE_CRUMB_N` crumbs and their counters, a ring (crumb at 2k, counter at 2k + 1), and its count in the last word.
pub const CORE_CRUMB_N: usize = 1 << 3;
/// Each core's last crumb in the report page, a word per core (MPIDR Aff1) at +G#400: the crumb's low 32 bits, and the counter shifted right 10 (about 42 us) in the high 32; cleaned to DRAM, so a watchdog reset leaves it (`bridge read FD600400 48`). The previous boot's at +G#480 (`notes_rotate`).
pub const CORE_CRUMB_LAST: usize = RAMOOPS_RESULT + 0x400;
pub static CORE_CRUMBS: [[core::sync::atomic::AtomicU64; 2 * CORE_CRUMB_N + 1]; 16] = [const { [const { core::sync::atomic::AtomicU64::new(0) }; 2 * CORE_CRUMB_N + 1] }; 16];
/// The last `CRUMB_RING` long stretches in time order (`crumb`): the counter at the end, and the ticks with the two crumbs (begin << 56 | end << 48).
pub const CRUMB_RING: usize = 1 << 8;
pub static CRUMB_RING_N: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static CRUMB_RING_E: [[core::sync::atomic::AtomicU64; 2]; CRUMB_RING] = [const { [const { core::sync::atomic::AtomicU64::new(0) }; 2] }; CRUMB_RING];

pub fn crumb(c: u64) {
    LAST_CRUMB.store(c, core::sync::atomic::Ordering::Relaxed);
    let mpidr: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
    let core = ((mpidr >> 8) & 0xF) as usize;
    {
        use core::sync::atomic::Ordering::Relaxed;
        // Every core's last crumbs and when (irqarm.rs's freeze snapshots them: what the core that took a late interrupt was doing while its interrupts were masked).
        let p = &CORE_CRUMBS[core];
        let k = p[2 * CORE_CRUMB_N].fetch_add(1, Relaxed) as usize & (CORE_CRUMB_N - 1);
        p[2 * k].store(c, Relaxed);
        p[2 * k + 1].store(cntpct(), Relaxed);
    }
    if core == crate::board::big() {
        use core::sync::atomic::Ordering::Relaxed;
        let t = cntpct();
        let gap = t.wrapping_sub(CRUMB_AT.swap(t, Relaxed));
        let prev = CRUMB_PREV.swap(c & 0xFF, Relaxed);
        let e = &CRUMB_GAP[(c & 0xFF) as usize];
        if gap > e[0].load(Relaxed) {
            e[0].store(gap, Relaxed);
            e[1].store(prev, Relaxed);
            e[2].store(t, Relaxed);
        }
        e[3].fetch_add((gap >= cntfrq() >> 11) as u64, Relaxed);
        // The stretches of 2^7 us or more in time order, but a thread's slice (D1 to D2) and the idle waits (B3 to B4, B5 to B6), long by design; the ring stops when devsched's trace freezes (`dev freeze`: the first late run of a device's waiter), so it ends at that run.
        let pair = prev << 8 | (c & 0xFF);
        if gap >= cntfrq() >> 13 && pair != 0xD1D2 && pair != 0xB3B4 && pair != 0xB5B6 && !crate::devsched::FROZEN.load(Relaxed) {
            let i = CRUMB_RING_N.fetch_add(1, Relaxed) as usize & (CRUMB_RING - 1);
            CRUMB_RING_E[i][0].store(t, Relaxed);
            CRUMB_RING_E[i][1].store(gap | pair << 48, Relaxed);
        }
    }
    if (4..=8).contains(&core) {
        note(core - 3, c | (core as u64) << 56);
    }
    // Every core's last crumb, the A510s' too (the Pro's resets of 2026-11-19 in Lumis's clips: core 0 held the kernel lock from a syscall's entry and nothing said which), kept through the reset.
    unsafe {
        let a = CORE_CRUMB_LAST + core % 9 * 8;
        write_volatile(a as *mut u64, (c & 0xFFFF_FFFF) | (cntpct() >> 10) << 32);
        core::arch::asm!("dc civac, {a}", a = in(reg) a as u64);
    }
    unsafe {
        write_volatile((RAMOOPS_RESULT + 0x00) as *mut u64, RESULT_MAGIC);
        write_volatile((RAMOOPS_RESULT + 0x18) as *mut u64, c);
        ferros_hal::mmio::cache_clean(RAMOOPS_RESULT, 0x20);
    }
}

/// Exynos EL3 monitor "privileged register" call: the secure monitor performs the MMIO access for us, so registers the S2MPU blocks from EL2 (the PMU) are still reachable. Same call Linux's set_priv_reg/get_priv_reg make (exynos-pd_el3.c): x0 = SMC_CMD_PRIV_REG, x1 = physical address, x2 = 0 read / 1 write, x3 = value. Returns x0: 0 on a successful write, the register value on a read.
const SMC_CMD_PRIV_REG: u64 = 0x8200_0504;

pub fn priv_reg(addr: u64, write: bool, val: u32) -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "smc #0",
            inout("x0") SMC_CMD_PRIV_REG => ret,
            inout("x1") addr => _,
            inout("x2") write as u64 => _,
            inout("x3") val as u64 => _,
            out("x4") _, out("x5") _, out("x6") _, out("x7") _,
            out("x8") _, out("x9") _, out("x10") _, out("x11") _,
            out("x12") _, out("x13") _, out("x14") _, out("x15") _,
            out("x16") _, out("x17") _,
        );
    }
    ret
}

/// Whether this core had an SError waiting, taken here at EL2 if it had (ISR_EL1.A, bit 8: a physical SError pending at EL2).
/// This is the EL3 poison rule's mechanism, read from the Pro's BL31 (bl31.factory, its vector entries at G#14C00-G#14F00 and G#3048): on every entry from below, EL3 checks ISR_EL1.A, and with one pending it rewinds ELR_EL3 to the SMC and returns, so the caller takes the SError first; after A#100 returns to the same SMC it panics, and never returns.
/// The kernel runs with SErrors masked (DAIF G#340), so it never takes one: an error answer to an earlier access (a block that is down, unclocked or secure, which reads 0 non-secure and errs) waits until the next firmware call, which then bounces and hangs.
/// Taken here instead, with SErrors unmasked for one instruction: the SError vector counts it and returns (main.rs `.Lexc_serror`, as aoc.rs `probe32` does), and the call that follows reaches EL3 clean.
pub fn take_serror() -> bool {
    let isr: u64;
    unsafe { core::arch::asm!("dsb sy", "isb", "mrs {i}, isr_el1", i = out(reg) isr) };
    if isr & (1 << 8) == 0 {
        return false;
    }
    unsafe { core::arch::asm!("mrs {d}, daif", "msr daifclr, #4", "isb", "msr daif, {d}", d = out(reg) _) };
    true
}

/// PMU SYSIP_DAT0 (pmu_alive G#1546_0000 + reboot-cmd-offset G#810): the reboot mode the bootloader reads after a reset. Values from pixel-zuma-reboot.c: G#FC bootloader, G#FA fastbootd, G#FF recovery, 0 normal.
pub const PMU_REBOOT_CMD: u64 = 0x1546_0810;

/// This core's power-mode hint (PMU CPU_INFORM, G#1546_0860 + 4 per core: 0 none, 1 C2, 2 cluster power-down) cleared, as Linux's online does (pmucal_cpu_enable) on each core it starts. A no-op after the bootloader, whose hints read 0; after the jump from Android the hv leaves 1 on each core it parked, and a core started with its hint still set could be powered down by the PMU whenever it idles.
static JUMPED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Whether this boot is the jump from a running Android: the hv's gate mark with answer 6, read before `ready::answered_by_hv` takes it (the X3's launch comes first). Called once at entry with ABL's x0 (or a RELOAD's tag); `jumped` reads the result.
/// A RELOAD (an odd x0) finds no gate mark, since the first kernel of the session took it: it is in a jumped session when the hv's counters say this power-on's Android was jumped from (`reload_in_jumped_session`), and then it runs as after a jump (Android's hardware was met this session, so the high bank stays held and sensors stay out) and answers fact 31 = 6 as the first kernel did. Until 2026-11-15 a reloaded kernel took such a session for a cold one and started sensors over Android's AoC.
pub fn detect_jump(x0: u64) {
    seed_report_read();
    RAM_RELOADED.store(x0 & 1 == 1, core::sync::atomic::Ordering::Relaxed);
    let g = crate::board::hv_gate_mark();
    let (mark, tel) = unsafe { (read_volatile(g as *const u64), read_volatile((g + 8) as *const u64)) };
    let hv = mark == 0x4741_5445_464F_5252;
    let reload_jumped = !hv && x0 & 1 == 1 && reload_in_jumped_session();
    // The kernel's own restart on a boot with no hv (restart.rs `early`: its armed record and `x0` its kept device tree): the same hardware a running ferros left, so the same path as the hv's answer 7, and fact 31 says 7 as it does there.
    #[cfg(all(feature = "pixel8", not(shim_handoff)))]
    let own = !hv && crate::restart::early(x0);
    #[cfg(not(all(feature = "pixel8", not(shim_handoff))))]
    let own = false;
    JUMPED.store((hv && matches!(tel & 0xFF, 6 | 7)) || reload_jumped || own, core::sync::atomic::Ordering::Relaxed);
    if own {
        crate::ready::GATE_TELEMETRY.store(crate::restart::ANSWER_RESTART, core::sync::atomic::Ordering::Relaxed);
    }
    FROM_ANDROID.store(hv && tel & 0xFF == 6, core::sync::atomic::Ordering::Relaxed);
    if reload_jumped {
        crate::ready::GATE_TELEMETRY.store(6, core::sync::atomic::Ordering::Relaxed);
    }
    // The first kernel of a session that is not a jump marks the hv's counters as an earlier session's: their last stage keeps its value with bit 63 set, so a later RELOAD in this session does not read them as its own (`reload_in_jumped_session`).
    // The power cycle that ends a jumped session does not decay them (b895, the cold boot after jump b894, still read its stage 6), so before this a reload into the cold session after a jump ran as jumped (b885).
    if x0 & 1 == 0 && !jumped() {
        hv_counters_stale();
    }
}

/// The hv core's counters' last stage (word 19) marked an earlier session's (bit 63), when the magic says they are there at all.
fn hv_counters_stale() {
    const STATS: usize = 0xFD60_0D00;
    unsafe {
        if read_volatile(STATS as *const u64) == 0x4856_434F_5245_3031 {
            let a = STATS + 19 * 8;
            write_volatile(a as *mut u64, read_volatile(a as *const u64) | 1 << 63);
            core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) a as u64);
        }
    }
}

/// The hv core's counters in the report page (ferros_hv hvcore STATS, G#FD60_0D00): word 0 its magic "HVCORE01", written with every counter cleared as the hv starts Android (`save_for_jump`, the Android path only), word 16 the jumps begun, word 19 the jump's last stage (6: ferros started).
/// A RELOAD keeps DRAM, so these are this power-on's: the magic, a jump begun and its last stage reached say this session began with the jump from Android.
/// A session that began on the gate's ferros path leaves the counters as the previous power-on did, and the power cycle that ends a jumped session does not decay them (b895 read b894's), so the first kernel of every session that is not a jump marks them an earlier session's (`detect_jump`, bit 63 of the last stage), and a cold session does not read as jumped.
fn reload_in_jumped_session() -> bool {
    const STATS: usize = 0xFD60_0D00;
    let w = |k: usize| unsafe { read_volatile((STATS + k * 8) as *const u64) };
    w(0) == 0x4856_434F_5245_3031 && w(16) != 0 && w(19) == 6
}
/// This boot met hardware a running system left (the jump from Android, answer 6, or ferros's own restart, answer 7, restart.rs): every driver that cannot yet bring its block up from any state stands down, and the display runs its whole modeset.
pub fn jumped() -> bool {
    JUMPED.load(core::sync::atomic::Ordering::Relaxed)
}
/// The jump from a running Android only (answer 6): what is Android's alone, its TRNG session (the hv's pool instead) and its parked cores (the boot core is the hv's core 3, and the X3 still to be launched). A restart boots on the X3 that ran ferros, with the firmware TRNG ferros's own.
static FROM_ANDROID: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub fn from_android() -> bool {
    FROM_ANDROID.load(core::sync::atomic::Ordering::Relaxed)
}

/// Whether core `aff1` (MPIDR Aff1) waits on the hv's mailbox: parked there by the jump from Android, powered, for `start_core` to send on.
pub fn on_mailbox(aff1: usize) -> bool {
    jumped() && unsafe { read_volatile((crate::board::hv_mailbox() + aff1 * 32 + 16) as *const u64) } == 1
}

/// Start core `aff1` (MPIDR Aff1; `mpidr` its whole affinity) at `entry` with x0 = `ctx`: PSCI CPU_ON, or after the jump the hv's mailbox. The jump leaves Android's cores parked and powered, because powering them back on through the secure firmware hung on one jump in two (2026-11-01/02); the context is written before the entry, which the parked core polls. A core that is not parked there (Android had it off) gets PSCI CPU_ON.
pub fn start_core(aff1: usize, mpidr: u64, entry: u64, ctx: u64) -> i64 {
    // A core Android had already taken offline is not on the mailbox: PSCI CPU_ON below, Linux's own way back from its own offline.
    let slot = crate::board::hv_mailbox() + aff1 * 32;
    if on_mailbox(aff1) {
        unsafe {
            write_volatile((0xFD60_0C80usize + aff1 * 8) as *mut u64, cntpct() | 1);
            write_volatile((slot + 8) as *mut u64, ctx);
            core::arch::asm!("dsb sy");
            write_volatile(slot as *mut u64, entry);
            core::arch::asm!("dsb sy", "sev");
        }
        return 0;
    }
    let ret: i64;
    unsafe { core::arch::asm!("smc #0", inout("x0") 0xC400_0003u64 => ret, in("x1") mpidr, in("x2") entry, in("x3") ctx) };
    ret
}

/// The jump hand-off trace (ferros_hv hvcore::TRACE): this core's arrival in ferros's Rust, at -G#80 from the hv's word.
/// A worker's progress after the jump, a word per core at G#FD60_0B00 + core*8 (cleaned to DRAM): 1 arrived, 2 GIC armed, 3 EL0 on, 4-6 the first loop passes, 8 the first slice taken. The thirty-second jump: three of the four workers arrived and took no slice.
pub fn worker_step(s: u64) {
    let mpidr: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
    let a = 0xFD60_0B00usize + ((mpidr >> 8) & 0xF) as usize * 8;
    unsafe {
        write_volatile(a as *mut u64, s | (cntpct() & !0xFF));
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) a as u64);
    }
}

/// The boot's mark trail in the report page (G#FD60_0240, cleaned to DRAM, cleared at entry): each step shifts a byte in, newest lowest, so a session that dies by watchdog leaves its last eight steps (`bridge read FD600240 8`). The pstore ring lost its position word on the dying jumps, so its lines after "ira combined" were overwritten by the next boot; the crumb page never was. Marks: G#10 ira combined, G#11-15 the probe's tune/ASV/HPM/DVFS reads and the anchor key, G#16 opening the vault, G#17 opened, G#18 into the service.
const MARK_TRAIL: usize = RAMOOPS_RESULT + 0x240;
pub fn mark_trail(m: u8) {
    unsafe {
        let p = MARK_TRAIL as *mut u64;
        // Mark 0 (entry) keeps the previous session's trail at +8 before clearing: a boot after a dead jump reads it there (`bridge read FD600248 8`).
        if m == 0 {
            write_volatile(p.add(1), read_volatile(p));
            core::arch::asm!("dc civac, {a}", a = in(reg) p.add(1) as u64);
        }
        let v = if m == 0 { 0 } else { read_volatile(p) << 8 | m as u64 };
        write_volatile(p, v);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) p as u64);
    }
}

/// The low two bits say how far: 1 into Rust, before `cpu_inform_clear`'s firmware call; 2 past it (`note_arrival_step(2)`). The seventh jump of 2026-11-03: the X3 took its entry with an intact hand-over block and never wrote the arrival, and that call came first.
/// The last session's hand-off words for cores 0-8, into the pstore ring before this boot starts any core over them (no heap yet): per core the arrival word (G#11-G#17: the entry step it reached; a counter: Rust, low bits 1 or 2) and the hv's two trace words. The ninth jump of 2026-11-03 froze at its first TRNG call with the X3 launched, and the cold boot after it overwrote the X3's marks.
pub fn pstore_prev_handoff() {
    let mut line = [0u8; 9 * 60 + 32];
    let mut n = 0;
    let mut put = |b: &[u8], n: &mut usize| {
        line[*n..*n + b.len()].copy_from_slice(b);
        *n += b.len();
    };
    put(b"ferros: last session's hand-off:", &mut n);
    for c in 0..9usize {
        put(&[b' ', b'c', b'0' + c as u8], &mut n);
        for base in [0xFD60_0B80usize, 0xFD60_0C80, 0xFD60_0C00] {
            let v = unsafe { read_volatile((base + c * 8) as *const u64) };
            let mut h = [b' '; 17];
            for k in 0..16 {
                let d = (v >> (60 - 4 * k)) & 0xF;
                h[k + 1] = if d < 10 { b'0' + d as u8 } else { b'A' + d as u8 - 10 };
            }
            put(&h, &mut n);
        }
    }
    put(b"\n", &mut n);
    pstore(&line[..n]);
}

pub fn note_arrival() {
    note_arrival_step(1);
}
pub fn note_arrival_step(s: u64) {
    let mpidr: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
    let a = 0xFD60_0B80usize + ((mpidr >> 8) & 0xF) as usize * 8;
    unsafe {
        write_volatile(a as *mut u64, (cntpct() & !3) | s);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) a as u64);
    }
}

pub fn cpu_inform_clear() {
    let mpidr: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
    let _ = priv_reg(0x1546_0860 + ((mpidr >> 8) & 0xF) * 4, true, 0);
}
pub const REBOOT_MODE_BOOTLOADER: u32 = 0xFC;
pub const REBOOT_MODE_RECOVERY: u32 = 0xFF;

/// Debug-snapshot (DSS) header, reserved-memory `header` node (G#D810_0000, 64 KiB, no-map). Offsets from debug-snapshot-def.h. The bootloader reads it to classify the last reset: Linux's clean-reboot path (dbg_snapshot_restart_handler) stamps EMERGENCY_REASON = DSS_SIGN_NORMAL_REBOOT, clears SCRATCH and every core's PANIC_STAT. Without that stamp the bootloader logs an unexpected "PIN Reset" (reason G#CECA) and boots normally with the reboot mode ignored — measured on hardware: mode G#FC written via EL3, bootloader read "Reboot mode: 0x0".
pub const DSS_HEADER: usize = 0xD810_0000;
pub const DSS_OFFSET_SCRATCH: usize = 0x100;
pub const DSS_OFFSET_EMERGENCY_REASON: usize = 0x300;
const DSS_OFFSET_PANIC_STAT: usize = 0x500;
const DSS_SIGN_NORMAL_REBOOT: u32 = 0xCAFE;
const NR_CPUS: usize = 9;

/// Mark the coming reset as a clean reboot in the DSS header, exactly as Linux's restart handler does.
pub fn dss_mark_clean_reboot() {
    unsafe {
        write_volatile((DSS_HEADER + DSS_OFFSET_EMERGENCY_REASON) as *mut u32, DSS_SIGN_NORMAL_REBOOT);
        write_volatile((DSS_HEADER + DSS_OFFSET_SCRATCH) as *mut u32, 0);
        for cpu in 0..NR_CPUS {
            write_volatile((DSS_HEADER + DSS_OFFSET_PANIC_STAT + cpu * 4) as *mut u32, 0);
        }
        ferros_hal::mmio::cache_clean(DSS_HEADER, 0x600);
        core::arch::asm!("dsb sy");
    }
}

/// Reset straight into the bootloader (fastboot): mark the reset clean in the DSS header, stamp the reboot mode through the EL3 monitor, then fire the cluster watchdog with a count of 1.
/// Why the watchdog and not PSCI: measured on husky, a PSCI SYSTEM_RESET issued by ferros comes back as RST_STAT PIN_RESET (reason G#CECA) and the bootloader reads "Reboot mode: 0x0" even though the EL3 readback showed G#FC just before; an APC watchdog reset (RST_STAT CLUSTER0_NONCPU_WDTRESET) with the same mode stamped boots into fastboot ("Reboot mode: 0xfc - Bootloader"). Linux's own PSCI reset comes back as PIN_RESET|PO_RESET with the mode intact, so EL3 treats the two differently; the watchdog sidesteps whatever that is.
/// Returns only if the monitor refused the write (nonzero) or the watchdog never fired, so the caller can report it.
/// Only from a cold session (ABL booted this ferros): there the watchdog's reset is warm, the PMU word survives it, and ABL keeps it for a watchdog reset (RST_STAT bit 0).
/// From a jumped session it does not reach the bootloader (2026-11-15, the Pro, b875: the ROM's USB recovery for two seconds, then back into ferros as b876): every reset ordered there has ended in a power cycle, which clears the PMU word, and after a power-on reset ABL takes the mode only from RSBM, the copy in the fuel gauge's storage that Linux writes with every reboot command (pixel-zuma-reboot.c `pixel_reboot_mode_set`) and ferros does not (ABL ripcurrent-16.4-14540574, its mode getter at G#C48C: RSBM valid and RST_STAT without bits 0 and 7, then PMU word := RSBM).
/// The service takes a jumped session's request across the reset in the vault instead (vault_boot `next_boot_keep`), and the cold boot after it comes here.
/// `reboot_to_bootloader` result when the watchdog never reset the SoC. Distinct from every EL3 return: the monitor reports errors as negative values (e.g. -1 = G#FFFF_FFFF_FFFF_FFFF), which an earlier u64::MAX sentinel could not be told apart from.
pub const WATCHDOG_DID_NOT_FIRE: u64 = 0xDEAD_B007;

/// ABL's log of this boot (BOOT.md: `bl_log` at G#FD80_0000, 512 KiB, text up to its first NUL; the boot before's at G#FD88_0000), overwritten by the next bootloader run.
const ABL_LOG: usize = 0xFD80_0000;
const ABL_LOG_LEN: usize = 512 << 10;
/// What ABL's log of this boot says about the reset that started it, for the flash log, where it outlives the next bootloader run (2026-11-15: the reset behind the Pro's ROM recovery was unreadable an hour later, two bootloader runs on).
/// Its lines naming the reset (RST_STAT, the reason, the mode, a `[PRE]` record of a crash it handled, its dump stage's start) and the PMIC's power-on and power-off sources, quoted in ABL's words with its 0x numbers written G#; a line is kept only for a person to read, never parsed.
/// Read only from DRAM ABL wrote; never the PMU (the EL3 poison rule).
pub fn abl_reset_lines() -> alloc::string::String {
    const KEYS: [&[u8]; 7] = [b"RST_STAT", b"Reboot reason", b"Reboot mode", b"reset message", b"DSS LOGS START", b"PWRONSRC", b"OFFSRC1"];
    // WHY the two caps: the text is ABL's, its length unknown to ferros; a line is copied into the heap and every kept line into one flash-log line.
    // PROOF: without them a log with no newline would grow one buffer to 512 KiB; the boot logs read so far run about 20 KiB with lines under 120 bytes, the reset's lines number under 16.
    const LINE_MAX: usize = 1 << 8;
    const OUT_MAX: usize = 1 << 11;
    let mut out = alloc::string::String::new();
    let mut line: alloc::vec::Vec<u8> = alloc::vec::Vec::with_capacity(LINE_MAX);
    let take = |line: &[u8], out: &mut alloc::string::String| {
        if out.len() >= OUT_MAX || !KEYS.iter().any(|k| line.windows(k.len()).any(|w| w == *k)) {
            return;
        }
        if !out.is_empty() {
            out.push_str("; ");
        }
        let t = line.trim_ascii();
        let mut i = 0;
        while i < t.len() {
            if t[i..].starts_with(b"0x") {
                out.push_str("G#");
                i += 2;
                while i < t.len() && t[i].is_ascii_hexdigit() {
                    out.push(t[i].to_ascii_uppercase() as char);
                    i += 1;
                }
                continue;
            }
            out.push(if (0x20..0x7F).contains(&t[i]) { t[i] as char } else { '.' });
            i += 1;
        }
    };
    let mut a = ABL_LOG;
    'scan: while a < ABL_LOG + ABL_LOG_LEN {
        let w = unsafe { read_volatile(a as *const u64) };
        for b in w.to_le_bytes() {
            if b == 0 {
                break 'scan;
            }
            if b == b'\n' {
                take(&line, &mut out);
                line.clear();
            } else if line.len() < LINE_MAX {
                line.push(b);
            }
        }
        a += 8;
    }
    take(&line, &mut out);
    out
}

/// A plain reset through EL3 (PSCI SYSTEM_RESET). Measured on husky: the bootloader reads it as "Reboot mode: 0x0", a normal boot of the active slot, which is what a launch of Android wants after `slot::set_active(0)`.
/// Run before every reset this kernel orders (AUTH.md): the vault drops the unlocked identity's key, its bytes overwritten, so a warm reset hands nothing to whatever boots next: Android after a launch, or a crash's next boot. Registered by the service once the vault is open.
pub static mut BEFORE_RESET: Option<fn()> = None;
/// ferros's memory zeroed on the way out (HV.md, dual boot; owner, 2026-11-02): a warm reset keeps DRAM, so whatever boots next (Android after a launch) would find ferros's working set where it was. The roots are in registers and die with the reset; everything else that ever held a decrypted thing is in these regions: the kernel heap (both regions: the vault's working set, capsules in flight), the arc pools (every process's memory), the driver DMA pools, and the display's regions (frames, sprites, the canvas); the apps' surfaces are frames of the pool since 2026-11-12, zeroed with every other frame held. The image's own data and the stack this runs on stay: the stack is in use, and the image holds no secret.
/// The workers are stopped first so no process writes behind the scrub. Each line is zeroed with `dc zva` and cleaned to DRAM at once, so the zeros are in memory before the reset discards the caches: about three quarters of a gigabyte, tens of milliseconds. Only with the cache map on (the zeroing instruction needs Normal memory) and the heap up: an early reset has nothing to scrub. The bytes and the microseconds go to the crumb page at G#FD60_0250 and G#FD60_0258.
#[cfg(not(shim_handoff))]
pub fn scrub_memory() {
    let sctlr: u64;
    unsafe { core::arch::asm!("mrs {v}, sctlr_el2", v = out(reg) sctlr) };
    let (hb, he) = crate::heap_bounds();
    if sctlr & 1 == 0 || hb == 0 {
        return;
    }
    reset_step(2);
    let regions: [(usize, usize); 10] = [
        (hb, he),
        // Less the kernel's kept copy at its start (restart.rs): the image and the device tree a restart starts from, nothing a session decrypted, and sealed read-only.
        crate::cachemap::heap2(),
        crate::cachemap::DMA_POOL,
        crate::cachemap::USB_DMA,
        crate::cachemap::DISPLAY_FB,
        crate::cachemap::DISPLAY_HEAP,
        crate::cachemap::DISPLAY_PHASES,
        crate::cachemap::DISPLAY_SPRITES,
        crate::cachemap::DISPLAY_CANVAS,
        crate::cachemap::GPU_MEM,
    ];
    // The processes' memory: every frame an arc, a surface or a GPU block holds (frames.rs; until 2026-11-11 the two arc pools whole, until 2026-11-12 the surfaces' own region, until 2026-11-13 the layer arena). Free frames were wiped as they came back.
    let total: usize = regions.iter().map(|&(lo, hi)| if hi > lo { hi - lo } else { 0 }).sum::<usize>() + crate::frames::taken_bytes();
    // Said before the zeroing: the allocator's own lists are in the heap, so nothing may allocate after it (the first cut formatted its line after, and the reset path died short of the EL3 reboot-mode stamp: two reboots to fastboot that landed as plain boots, 2026-11-03).
    pstore(alloc::format!("memory scrub before the reset: {} MiB\n", total >> 20).as_bytes());
    crate::smp::stop_all();
    reset_step(3);
    let t0 = cntpct();
    for &(lo, hi) in &regions {
        if hi <= lo {
            continue;
        }
        let mut a = lo;
        while a < hi {
            unsafe { core::arch::asm!("dc zva, {a}", "dc cvac, {a}", a = in(reg) a) };
            a += 64;
        }
    }
    // The frames by their own addresses, which are the kernel's and writable (cachemap frame_block): a grants page or a masked process's code is read-only only through its window. Until 2026-11-11 the pools themselves were those read-only pages, and the scrub had to turn them back first (akita, 2026-11-06: FAR G#8300_0000).
    crate::frames::scrub();
    unsafe { core::arch::asm!("dsb sy") };
    let us = cntpct().wrapping_sub(t0) * 1_000_000 / cntfrq();
    reset_step(4);
    unsafe {
        write_volatile(0xFD60_0250 as *mut u64, total as u64);
        write_volatile(0xFD60_0258 as *mut u64, us);
        // Cleaned to DRAM, as the trail words are: the report page is cacheable under the map, and the reset discards the caches.
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) 0xFD60_0250u64);
    }
}

/// The reset path's own steps, in the report page at G#FD60_0F00 (a magic word) and G#FD60_0F08 (the step: 1 the hook done, 2 the scrub's checks passed, 3 the workers stopped, 4 the memory zeroed), for reading after the boot that follows.
pub fn reset_step(s: u64) {
    unsafe {
        write_volatile(0xFD60_0F00 as *mut u64, 0x4245_4652_4553_4554);
        write_volatile(0xFD60_0F08 as *mut u64, s);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) 0xFD60_0F00u64);
    }
}

pub fn before_reset() {
    if let Some(f) = unsafe { BEFORE_RESET } {
        f();
    }
    reset_step(1);
    #[cfg(not(shim_handoff))]
    scrub_memory();
}

/// ANDROID_ONCE (ferros_hv gate.rs, "ANDROID1" at G#FD60_0FF8 in the ramoops page): the hv's gate at the next boot goes on into Android, once, with no attest screen and nothing asked. Left by two callers and no other, each only with a person already attested (owner, 2026-12-12; docs/BOOT.md "The two ways into Android"): the service loop's launch for "start Android now" on the settings' Android page (service.rs `ANDROID_REQ`), and `diag android` over the cable (service.rs). Cleaned to DRAM, since the gate reads it with the caches off; Android cannot write that page (the hv maps it read-only), so it cannot leave the word for itself.
/// Not in a production build, so nothing there can leave the word (owner, 2026-11-24: pure ferros, no Android beside it); a production hv honours no word either (ferros_hv gate.rs `ask`).
#[cfg(not(ferros_production))]
pub fn android_once() {
    unsafe {
        let p = 0xFD60_0FF8usize as *mut u64;
        write_volatile(p, 0x414E_4452_4F49_4431);
        core::arch::asm!("dc civac, {a}", "dsb sy", a = in(reg) p as u64);
    }
}

pub fn reboot() -> ! {
    // komodo bring-up: a firmware reset there loses the RAM and with it the session's lines (every quick reset of 2026-12-15 came back with no log), while a watchdog reset keeps them, so on komodo a reset is the watchdogs left unpetted.
    if crate::board::komodo() {
        pstore(b"ferros: komodo: a reset was asked for; the watchdogs are left to do it, so this log is kept\n");
        RESET_ORDERED.store(true, core::sync::atomic::Ordering::Relaxed);
        loop {
            core::hint::spin_loop();
        }
    }
    before_reset();
    dss_mark_clean_reboot();
    unsafe { core::arch::asm!("smc #0", in("x0") 0x8400_0009u64, options(noreturn)) }
}

/// PSCI SYSTEM_OFF after the reset path's own steps (`before_reset`: the identity's keys dropped): the PMIC cuts the rails as the killswitch's chord does (KILLSWITCH.md), so the next power-on is a cold boot. A removal's end (service.rs `RELEASE_OFF`; owner, 2026-11-22).
pub fn power_off() -> ! {
    before_reset();
    dss_mark_clean_reboot();
    unsafe { core::arch::asm!("smc #0", in("x0") 0x8400_0008u64, options(noreturn)) }
}

pub fn reboot_to_bootloader() -> u64 {
    reboot_to_mode(REBOOT_MODE_BOOTLOADER)
}

/// As `reboot_to_bootloader`, into the given reboot mode (PMU_REBOOT_CMD's word: REBOOT_MODE_BOOTLOADER, REBOOT_MODE_RECOVERY).
pub fn reboot_to_mode(mode: u32) -> u64 {
    before_reset();
    dss_mark_clean_reboot();
    let r = priv_reg(PMU_REBOOT_CMD, true, mode);
    if r != 0 {
        return r;
    }
    RESET_ORDERED.store(true, core::sync::atomic::Ordering::Relaxed);
    // Fire the cluster watchdogs: count = reload = 1, prescaler 0, DIV16, RSTEN, so the counter expires every tick. Measured on husky with payloads/wdtfire: the reset is NOT immediate — these watchdogs reset the SoC about 15-20 s after they start expiring (a single expiry with the running configuration reset ~1 min later), so this waits up to 64 s by the clock. Writes are spaced 1 ms apart (the block sits behind a slow clock; back-to-back writes with the I-cache on were not proven). The bootloader then reads the stamped mode and stops in fastboot (RST_STAT CLUSTER0_NONCPU_WDTRESET, "Reboot mode: 0xfc").
    let ms = |n: u64| {
        let t0 = cntpct();
        while cntpct().wrapping_sub(t0) < cntfrq() / 1000 * n {
            core::hint::spin_loop();
        }
    };
    for &wdt in &WATCHDOGS {
        unsafe {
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
    let t0 = cntpct();
    while cntpct().wrapping_sub(t0) < cntfrq() * 64 {
        core::hint::spin_loop();
    }
    // Still here after 64 s: report it, and let the watchdogs be petted again.
    RESET_ORDERED.store(false, core::sync::atomic::Ordering::Relaxed);
    crumb(0xB7);
    WATCHDOG_DID_NOT_FIRE
}

/// PSCI SYSTEM_RESET with nothing before it: for a path that has already been through `before_reset` (its scrub zeroed the heap, so nothing may allocate or log after it).
pub fn reset_now() -> ! {
    unsafe {
        core::arch::asm!(
            "dsb sy",
            "mov w0, #0x0009",
            "movk w0, #0x8400, lsl #16",
            "smc #0",
            options(nomem, nostack, noreturn),
        );
    }
}

/// PSCI SYSTEM_RESET: warm reset, DRAM (and the ramoops report) survives, the bootloader boots Android, which prints the report.
pub fn psci_reset() -> ! {
    before_reset();
    unsafe {
        core::arch::asm!(
            "dsb sy",
            "mov w0, #0x0009",
            "movk w0, #0x8400, lsl #16",
            "smc #0",
            options(nomem, nostack, noreturn),
        );
    }
}

/// HSI0 S2MPU in front of the USB DMA master.
const S2MPU_HSI0: usize = 0x1107_0000;
/// USB SYSMMU (samsung sysmmu v9). Per-VM control at 0x8000 + vm * 0x1000, bit 0 = translation enable; VM count in NUM_CONTEXT (0x100) bits 4:0.
const USB_SYSMMU: usize = 0x1104_0000;
const SYSMMU_CTRL_VM: usize = 0x8000;
const SYSMMU_VM_STRIDE: usize = 0x1000;
const SYSMMU_NUM_CONTEXT: usize = 0x100;

pub fn cntpct() -> u64 {
    let v: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) v) };
    v
}

pub fn cntfrq() -> u64 {
    let v: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) v) };
    // Unprogrammed CNTFRQ would make every timeout zero; fall back to the Tensor G3 arch timer rate.
    if v == 0 { 24_576_000 } else { v }
}

/// Append "LABEL=<8 hex digits>\n".
pub fn append_hex(log: &mut alloc::vec::Vec<u8>, label: &[u8], val: u32) {
    log.extend_from_slice(label);
    let hex = b"0123456789ABCDEF";
    for i in (0..8).rev() {
        log.push(hex[((val >> (i * 4)) & 0xF) as usize]);
    }
    log.push(b'\n');
}

/// Set by the service loop while it runs a command from the USB process: `queue_pt_response` then keeps the reply raw.
pub static RAW_REPLY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Whether a raw reply was queued at all: the kernel's own USB sends nothing for some commands (a reload or reboot that acts, a reload with nothing staged), and the process must not send an empty reply in their place.
pub static RAW_REPLIED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Frame a response as a PT outbound transfer: SPEC + DATA packets each padded to exactly 512 so the idle pump's 512-byte chunks align with packet boundaries (blast mode, no FIN — see the cold-boot loop).
pub fn queue_pt_response(out: &mut alloc::vec::Vec<u8>, payload: &[u8]) {
    out.clear();
    // A command the USB process handed over (ptlink.rs) is answered raw: the process frames the reply itself.
    if RAW_REPLY.load(core::sync::atomic::Ordering::Relaxed) {
        out.extend_from_slice(payload);
        RAW_REPLIED.store(true, core::sync::atomic::Ordering::Relaxed);
        return;
    }
    let mut ob_bitmap = alloc::vec![0u64; ferros_cable::transfer::outbound_bitmap_words(payload.len())];
    let mut spec_buf = [0u8; 512];
    if let Some((mut ob, spec_len)) = OutboundTransfer::start(ferros_cable::StreamId::FIRST, payload, &mut ob_bitmap, &mut spec_buf) {
        out.extend_from_slice(&spec_buf[..spec_len]);
        out.resize(512, 0);
        let mut pkt = [0u8; 512];
        while !ob.all_sent() {
            let plen = ob.next_data_packet(payload, &mut pkt);
            if plen == 0 {
                break;
            }
            let start = out.len();
            out.extend_from_slice(&pkt[..plen]);
            out.resize(start + 512, 0);
        }
    }
}

/// SYSMMU + S2MPU state as Linux left it, and what the disable read back. DIAG reports it.
pub struct DmaPath {
    pub s2mpu_ctrl: u32,
    pub num_vm: usize,
    pub vm_ctrl_before: [u32; 8],
    pub vm_ctrl_after: [u32; 8],
}

/// After a jump from Android, at the service's start: the HSI0 S2MPU denied all instead of opened (2026-11-15). Android's DWC3 may still hold a running transfer list at IOVAs its SysMMU translated, and opening the path before anything reset the controller would let it write those addresses as physical ones; the `usb` switch opens the path only after it has reset the controller (`usb_controller_reset`, ptlink.rs). What Android left is still reported (the S2MPU's control word, each VM context's).
pub fn close_usb_dma_path() -> DmaPath {
    let rd = |a: usize| unsafe { read_volatile(a as *const u32) };
    let s2mpu_ctrl = rd(S2MPU_HSI0);
    let num_vm = ((rd(USB_SYSMMU + SYSMMU_NUM_CONTEXT) & 0x1F) as usize).clamp(1, 8);
    let mut d = DmaPath { s2mpu_ctrl, num_vm, vm_ctrl_before: [0; 8], vm_ctrl_after: [0; 8] };
    for vm in 0..num_vm {
        d.vm_ctrl_before[vm] = rd(USB_SYSMMU + SYSMMU_CTRL_VM + vm * SYSMMU_VM_STRIDE);
        d.vm_ctrl_after[vm] = d.vm_ctrl_before[vm];
    }
    let r = crate::s2mpu::deny_all(S2MPU_HSI0);
    crate::flashlog::line(&alloc::format!("usb: HSI0's S2MPU denied all after the jump until the controller is reset: G#{r:X} (1 = done; it read G#{s2mpu_ctrl:X})"));
    d
}

/// The DWC3's device controller reset (DCTL: Run/Stop off, CSFTRST, then CSFTRST self-clearing, a hardware handshake of at most 2^16 reads), as the USB process's own init does: whatever transfer list a previous owner left stops before the DMA path opens. Only once the `usb` switch has put the path's clocks and isolation back (`pixel8_usb_path_restore`): a register access to a gated controller would hang the bus. True when CSFTRST cleared.
pub fn usb_controller_reset() -> bool {
    const DCTL: usize = 0x1121_C704;
    let dctl = unsafe { read_volatile(DCTL as *const u32) };
    unsafe { write_volatile(DCTL as *mut u32, (dctl & !(1 << 31)) | (1 << 30)) };
    for _ in 0..1 << 16 {
        if unsafe { read_volatile(DCTL as *const u32) } & (1 << 30) == 0 {
            return true;
        }
    }
    false
}

/// Put the DWC3 DMA master on physical addresses: bypass the HSI0 S2MPU, disable translation in every SYSMMU VM context.
pub fn open_usb_dma_path() -> DmaPath {
    let rd = |a: usize| unsafe { read_volatile(a as *const u32) };
    let wr = |a: usize, v: u32| unsafe { write_volatile(a as *mut u32, v) };
    let s2mpu_ctrl = rd(S2MPU_HSI0);
    wr(S2MPU_HSI0 + 0x54, 0xFF);
    wr(S2MPU_HSI0, 0);
    let num_vm = ((rd(USB_SYSMMU + SYSMMU_NUM_CONTEXT) & 0x1F) as usize).clamp(1, 8);
    let mut d = DmaPath { s2mpu_ctrl, num_vm, vm_ctrl_before: [0; 8], vm_ctrl_after: [0; 8] };
    for vm in 0..num_vm {
        let reg = USB_SYSMMU + SYSMMU_CTRL_VM + vm * SYSMMU_VM_STRIDE;
        d.vm_ctrl_before[vm] = rd(reg);
        wr(reg, d.vm_ctrl_before[vm] & !1);
        d.vm_ctrl_after[vm] = rd(reg);
    }
    unsafe { core::arch::asm!("dsb sy") };
    d
}

/// Instruction cache on (SCTLR_EL2.I). Both boot paths enter with the MMU and caches off; with I=0 every instruction fetch goes to DRAM (a 258 KB RELOAD took ~55 s, ~3 s with I=1). With the MMU off, I=1 makes fetches Normal inner write-through cacheable and touches nothing on the data side, so DMA coherency is unaffected. Code is only ever written by the RELOAD stub and RUN staging, and both invalidate the I-cache before executing it.
pub fn enable_icache() {
    unsafe {
        core::arch::asm!(
            "ic iallu",
            "dsb sy",
            "mrs {t}, sctlr_el2",
            "orr {t}, {t}, #(1 << 12)",
            "msr sctlr_el2, {t}",
            "isb",
            t = out(reg) _,
        );
    }
}

/// The previous run's report block (32 words at RAMOOPS_RESULT), if it carries the result magic. Read it before `arm_safety`, which zeroes the report slots. Ramoops DRAM survives warm resets (PSCI, watchdog), so a cold boot can show why the last session ended.
pub fn read_report() -> Option<[u64; 32]> {
    let mut r = [0u64; 32];
    for (i, w) in r.iter_mut().enumerate() {
        *w = unsafe { read_volatile((RAMOOPS_RESULT + i * 8) as *const u64) };
    }
    if r[0] == RESULT_MAGIC { Some(r) } else { None }
}

/// Minimal report for a run without a vault probe (the cold boot): magic, the exit crumb, the sync exception count.
pub fn report_exit(exit: u8) {
    LAST_CRUMB.store(exit as u64, core::sync::atomic::Ordering::Relaxed);
    unsafe {
        write_volatile(RAMOOPS_RESULT as *mut u64, RESULT_MAGIC);
        write_volatile((RAMOOPS_RESULT + 0x18) as *mut u64, exit as u64);
        write_volatile((RAMOOPS_RESULT + 0x28) as *mut u64, crate::exception_count());
        ferros_hal::mmio::cache_clean(RAMOOPS_RESULT, 0x40);
    }
}


/// A canary across the kernel's .bss: 64 KiB of a known pattern, written once at boot and checked by DIAG (CANARY_BAD, CANARY_AT, CANARY_VAL). A reloaded generation read garbage from its statics (UFS_LOST came back as an address, 2026-10-23); the first word to change, and what it changed to, names the writer.
static mut CANARY: [u64; 8192] = [0; 8192];
pub fn canary_init() {
    unsafe {
        for (i, w) in (*(&raw mut CANARY)).iter_mut().enumerate() {
            core::ptr::write_volatile(w, 0xC0FF_EE00_0000_0000 | i as u64);
        }
    }
}
/// (words changed, address of the first, its value).
pub fn canary_check() -> (u32, usize, u64) {
    let mut bad = 0u32;
    let mut first = (0usize, 0u64);
    unsafe {
        for (i, w) in (*(&raw const CANARY)).iter().enumerate() {
            let v = core::ptr::read_volatile(w);
            if v != 0xC0FF_EE00_0000_0000 | i as u64 {
                if bad == 0 {
                    first = (w as *const u64 as usize, v);
                }
                bad += 1;
            }
        }
    }
    (bad, first.0, first.1)
}
pub fn canary_base() -> usize {
    unsafe { &raw const CANARY as usize }
}

unsafe extern "C" {
    static __stack_bottom: u8;
    static __stack_top: u8;
}
const STACK_PAINT: u64 = 0x5AC4_5AC4_5AC4_5AC4;
/// Paint the kernel stack below the current frame, so `stack_used_max` can read how deep it has ever gone.
pub fn stack_paint() {
    unsafe {
        let sp: u64;
        core::arch::asm!("mov {}, sp", out(reg) sp);
        let bottom = &raw const __stack_bottom as usize;
        let mut a = bottom;
        while a + 8 <= (sp as usize).saturating_sub(512) {
            core::ptr::write_volatile(a as *mut u64, STACK_PAINT);
            a += 8;
        }
    }
}
/// (stack size, deepest use so far in bytes): the first word from the bottom that is no longer paint.
pub fn stack_used_max() -> (u32, u32) {
    unsafe {
        let bottom = &raw const __stack_bottom as usize;
        let top = &raw const __stack_top as usize;
        let mut a = bottom;
        while a + 8 <= top && core::ptr::read_volatile(a as *const u64) == STACK_PAINT {
            a += 8;
        }
        ((top - bottom) as u32, (top - a) as u32)
    }
}
