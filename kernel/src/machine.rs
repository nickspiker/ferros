//! The machine under the kernel's logic, by name: what a call handler or the scheduler asks of the processor itself.
//! Each is the one instruction, or the few, that stood where it is now called, compiled in place (`inline(always)`): the device's kernel is the same code as before the names (its `.text` compared at each move).
//! The names are the seam a demo build stands on (owner, 2026-12-18: "Production, development and demo", "the thinnest fucking shim possible leading to the REAL GODDAMMNNNN OS"): a kernel built for a browser gives each a body of the page's and takes every file above this one as it is.

/// The counter (`cntpct_el0`), in its own ticks.
#[inline(always)]
pub fn ticks() -> u64 {
    let now: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) now) };
    now
}

/// This core, as the processor names it (`mpidr_el1`, whole).
#[inline(always)]
pub fn core_name() -> u64 {
    let mpidr: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr) };
    mpidr
}

/// Interrupts taken on this core from here.
#[inline(always)]
pub fn irq_open() {
    unsafe { core::arch::asm!("msr daifclr, #2") };
}

/// Interrupts held off on this core from here.
#[inline(always)]
pub fn irq_shut() {
    unsafe { core::arch::asm!("msr daifset, #2") };
}

/// Every core waiting for an event wakes and looks (`sev`).
#[inline(always)]
pub fn wake() {
    unsafe { core::arch::asm!("sev") };
}

/// Core `c` interrupted to look at its queue (SGI 3 to it alone), what was written before it visible to it first.
#[inline(always)]
pub fn poke(c: usize) {
    unsafe { core::arch::asm!("dsb sy", "msr S3_0_C12_C11_5, {v}", "isb", v = in(reg) ((c as u64) << 16) | (3u64 << 24) | 1) };
}

/// Every other core interrupted to look at its queue (SGI 1 to all but this one).
#[inline(always)]
pub fn poke_others() {
    unsafe { core::arch::asm!("msr S3_0_C12_C11_5, {v}", "isb", v = in(reg) (1u64 << 40) | (1u64 << 24)) };
}

/// Everything written so far is in memory before the next instruction (`dsb sy`).
#[inline(always)]
pub fn settle() {
    unsafe { core::arch::asm!("dsb sy") };
}

/// The cache line holding address `x` written out and dropped (`dc civac`).
#[inline(always)]
pub fn line_out(x: usize) {
    unsafe { core::arch::asm!("dc civac, {x}", x = in(reg) x) };
}

/// The slice timer of this core (the EL2 physical timer): its control word, where it ends, set to fire `ticks` from now, and off.
#[inline(always)]
pub fn slice_ctl() -> u64 {
    let ctl: u64;
    unsafe { core::arch::asm!("mrs {}, cnthp_ctl_el2", out(reg) ctl) };
    ctl
}

/// `slice_ctl` written straight into a variable declared before it (process.rs `ferros_el0_preempt` says why it has this form).
macro_rules! slice_ctl_into {
    ($v:ident) => {
        unsafe { core::arch::asm!("mrs {}, cnthp_ctl_el2", out(reg) $v) }
    };
}
pub(crate) use slice_ctl_into;

#[inline(always)]
pub fn slice_end() -> u64 {
    let end: u64;
    unsafe { core::arch::asm!("mrs {}, cnthp_cval_el2", out(reg) end) };
    end
}

#[inline(always)]
pub fn slice_arm(ticks: u64) {
    unsafe { core::arch::asm!("msr cnthp_tval_el2, {t}", "mov {c}, #1", "msr cnthp_ctl_el2, {c}", "isb", t = in(reg) ticks, c = out(reg) _) };
}

#[inline(always)]
pub fn slice_off() {
    unsafe { core::arch::asm!("msr cnthp_ctl_el2, xzr", "isb") };
}

/// Interrupts held off on this core, and what they were before, for `irq_back`.
#[inline(always)]
pub fn irq_hold() -> u64 {
    let daif: u64;
    unsafe { core::arch::asm!("mrs {}, daif", "msr daifset, #2", out(reg) daif) };
    daif
}

/// Interrupts on this core as `irq_hold` found them.
#[inline(always)]
pub fn irq_back(daif: u64) {
    unsafe { core::arch::asm!("msr daif, {}", in(reg) daif) };
}

/// The counter's event stream as set (`cnthctl_el2`, whole): which counter bit wakes a core waiting for an event.
#[inline(always)]
pub fn stream_ctl() -> u64 {
    let v: u64;
    unsafe { core::arch::asm!("mrs {}, cnthctl_el2", out(reg) v) };
    v
}

/// The counter's event stream set.
#[inline(always)]
pub fn stream_set(v: u64) {
    unsafe { core::arch::asm!("msr cnthctl_el2, {}", "isb", in(reg) v) };
}

/// This core asleep until an interrupt, or `ticks` from now at the latest (`wfi` under the slice timer, the timer off after).
#[inline(always)]
pub fn nap(ticks: u64) {
    unsafe { core::arch::asm!("msr cnthp_tval_el2, {t}", "mov {c}, #1", "msr cnthp_ctl_el2, {c}", "isb", "wfi", "msr cnthp_ctl_el2, xzr", "isb", t = in(reg) ticks, c = out(reg) _) };
}

/// This core asleep until an event (a `wake`, the event stream, an interrupt), or `ticks` from now at the latest (`wfe` under the slice timer, the timer off after).
#[inline(always)]
pub fn doze(ticks: u64) {
    unsafe { core::arch::asm!("msr cnthp_tval_el2, {t}", "mov {c}, #1", "msr cnthp_ctl_el2, {c}", "isb", "wfe", "msr cnthp_ctl_el2, xzr", "isb", t = in(reg) ticks, c = out(reg) _) };
}
