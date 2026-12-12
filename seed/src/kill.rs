//! The kill switch while the seed runs: volume up + volume down held together is PSCI SYSTEM_OFF, the power cut, as everywhere else (docs/KILLSWITCH.md; kernel/src/killswitch.rs; hv/src/main.rs `chord`).
//!
//! Why here: the seed takes no interrupts, and once the hv's core or a kernel has branched into it nothing else reads the keys until the kernel it starts arms its own killswitch.
//! Measured on husky 2026-12-12: a jump from Android that stopped held the screen for about 45 s, and the chord did nothing in all of it.
//! So the two pins are read where the seed waits: once a block read or written, in the rail's settle waits, between the steps of the flash's bring-up, and in every halt (the crash vector's loop reads them in assembly, main.rs).
//! Not covered: a wait inside the UFS driver (ferros_hal: a command that never completes is given up after 4 s) and a register access that never returns; the watchdog ends those.
//! An interrupt would cover them, as the kernel's killswitch does: the pins' two lines routed to this core, the interface up, an IRQ vector that reads the pins. That is the GIC's bring-up from any state another system left, and it is not in the seed.
//!
//! The pins are only read, never set up: every way into the seed today has made them readable before it (the hv arms them as pulled-up inputs at its start, a kernel and Android run them as interrupt pins, and DAT reads the pad in both).
//! NOT RUN ON A DEVICE.

use crate::board;
use core::ptr::read_volatile;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Whether the two pins have been read in any state but both pressed since the seed started.
static SEEN_UP: AtomicBool = AtomicBool::new(false);
/// The level the seed runs at, for `take_serror`.
static LEVEL: AtomicU64 = AtomicU64::new(0);

/// The level the seed was entered at, kept for the power cut's firmware call.
pub fn start(el: u64) {
    LEVEL.store(el, Relaxed);
}

/// Read the two pins; both pressed is the power cut, at once.
pub fn check() {
    let (a4, a6) = unsafe { (read_volatile(board::GPA4_DAT as *const u32), read_volatile(board::GPA6_DAT as *const u32)) };
    let both = a4 & (1 << board::VOL_DOWN_PIN) == 0 && a6 & (1 << board::VOL_UP_PIN) == 0;
    if !both {
        SEEN_UP.store(true, Relaxed);
        return;
    }
    // WHY: both pins reading pressed count only once they have been read in another state. PROOF: the bootloader hands the two pins over reading 0, pressed, until something makes them pulled-up inputs (hv/src/main.rs `chord::arm`: the hv's chord fired on its first trap, 2026-10-17), and they can read pressed for a moment after a reset (`early_to_fastboot_if_held`, the same day).
    // A seed entered with the pins in that state, as one started by the bootloader with no hv before it would be, would cut the power at its first read, on every boot, with nobody touching a key.
    // A key held from before the seed started does not block it: power + volume up is still down when the hv's jump enters the seed, volume down reads released, and the chord counts the moment volume down joins.
    if !SEEN_UP.load(Relaxed) {
        return;
    }
    crate::log::line(&[&"ferros seed: kill chord: power off"]);
    // An SError left waiting stops the firmware call from completing (main.rs `take_serror`), and one waits after the flash's bring-up: taken first.
    let _ = crate::take_serror(LEVEL.load(Relaxed));
    unsafe {
        core::arch::asm!("smc #0", inout("x0") 0x8400_0008u64 => _, out("x1") _, out("x2") _, out("x3") _, out("x4") _, out("x5") _, out("x6") _, out("x7") _, out("x8") _, out("x9") _, out("x10") _, out("x11") _, out("x12") _, out("x13") _, out("x14") _, out("x15") _, out("x16") _, out("x17") _);
    }
    // The call does not return; if it did, the watchdog ends this.
    loop {
        core::hint::spin_loop();
    }
}
